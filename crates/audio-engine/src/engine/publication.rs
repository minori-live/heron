use super::{
    Arc, AtomicBool, AtomicU32, AtomicU64, AudioEngine, AudioPluginProcessorHandle,
    AuditionPlayback, CompiledAudioGraphSnapshot, EngineCommand, HashMap, InputPeakBank,
    MAX_OUTPUT_CHANNELS, MeterAtomics, MixerParameterPreview, MixerRuntime, MixerSnapshot,
    Ordering, Producer, RealtimeParameterCommand, ResolvedMixerGraph, Result, RunningAudioEngine,
    TRANSPORT_RECORDING, TRANSPORT_STOPPED, TransportAction, TransportClockHandle, TransportShared,
    TransportSnapshot, TryLockError, audio_error, build_mixer_runtime, compiled_graph_snapshot,
    invalid_config, prepare_clip_samples, resolve,
};
use heron_dsp_runtime::protocol::{LiveMixerGraph, MediaFileRange};

/// Immutable input for a supervised graph-worker compile.
pub struct GraphBuildInput {
    pub(super) graph: ResolvedMixerGraph,
    pub(super) build_generation: u64,
    pub(super) transport: Arc<TransportShared>,
    pub(super) input_peaks: Arc<InputPeakBank>,
    /// The plug-in endpoints the graph's instances refer to, keyed by instance
    /// id. A handle cannot be serialised, so it is not part of the graph.
    pub(super) plugin_slots: HashMap<String, AudioPluginProcessorHandle>,
}

impl GraphBuildInput {
    pub fn build_generation(&self) -> u64 {
        self.build_generation
    }
}

/// Preallocated runtime + diagnostic snapshot produced by a graph worker.
pub struct CompiledGraphBuild {
    pub(super) runtime: Box<MixerRuntime>,
    pub(super) snapshot: CompiledAudioGraphSnapshot,
    pub(super) source_graph: ResolvedMixerGraph,
}

impl CompiledGraphBuild {
    /// Five milliseconds per side; storage is allocated during graph compilation.
    pub fn enable_live_cut(&mut self) {
        self.runtime.cut_frames = (self.runtime.sample_rate / 200).max(1);
    }

    pub fn build_generation(&self) -> u64 {
        self.runtime.build_generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishOutcome {
    Published,
    Superseded,
}

impl AudioEngine {
    pub(super) fn engine_transport_handles(
        &self,
        sample_rate: u32,
    ) -> Result<(Arc<TransportShared>, Arc<InputPeakBank>)> {
        let guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        if let Some(engine) = guard.as_ref() {
            Self::validate_session_sample_rate(engine.metrics.sample_rate, sample_rate)?;
        }
        Ok(guard.as_ref().map_or_else(
            || {
                (
                    Arc::new(TransportShared {
                        state: Arc::new(AtomicU32::new(TRANSPORT_STOPPED)),
                        position_frames: Arc::new(AtomicU64::new(0)),
                        position_ticks: Arc::new(AtomicU64::new(0)),
                        sample_rate: AtomicU32::new(sample_rate),
                        effective_bpm_bits: AtomicU64::new(f64::NAN.to_bits()),
                        clock_source: AtomicU32::new(0),
                        waiting_for: AtomicU32::new(0),
                        loop_enabled: AtomicBool::new(false),
                        loop_has_range: AtomicBool::new(false),
                        loop_start_tick: AtomicU64::new(0),
                        loop_end_tick: AtomicU64::new(0),
                    }),
                    Arc::new(InputPeakBank::new()),
                )
            },
            |engine| {
                (
                    Arc::clone(&engine.transport),
                    Arc::clone(&engine.input_peaks),
                )
            },
        ))
    }

    pub(super) fn validate_session_sample_rate(
        engine_sample_rate: u32,
        graph_sample_rate: u32,
    ) -> Result<()> {
        if engine_sample_rate != graph_sample_rate {
            return Err(invalid_config(
                "mixer sample rate does not match the audio engine session rate",
            ));
        }
        Ok(())
    }

    /// Allocate a build generation and capture transport handles. Heavy compile
    /// work must run on a supervised graph worker via
    /// [`compile_graph_build`].
    pub fn begin_graph_build(
        &self,
        graph: &LiveMixerGraph,
        revision: u64,
    ) -> Result<GraphBuildInput> {
        let graph = resolve::resolve_graph(revision, graph).map_err(invalid_config)?;
        self.begin_resolved_build(graph)
    }

    /// Begins a build from a graph the engine already resolved.
    ///
    /// A latency change mutates the published graph in place, so that path
    /// rebuilds from the resolved form rather than re-resolving the wire.
    pub fn begin_resolved_build(&self, graph: ResolvedMixerGraph) -> Result<GraphBuildInput> {
        let build_generation = self.next_build_generation.fetch_add(1, Ordering::Relaxed);
        let (transport, input_peaks) = self.engine_transport_handles(graph.sample_rate)?;
        Ok(GraphBuildInput {
            graph,
            build_generation,
            transport,
            input_peaks,
            plugin_slots: self.plugin_slots()?,
        })
    }

    /// Rebuild the retained committed runtime after a stream restart, including
    /// runtime-only latency and parameter updates at that same document revision.
    pub fn begin_committed_graph_restoration(&self, revision: u64) -> Result<GraphBuildInput> {
        let graph = self
            .last_native_graph
            .lock()
            .map_err(|_| audio_error("last mixer graph lock", "poisoned"))?
            .as_ref()
            .filter(|graph| graph.generation == revision)
            .cloned()
            .ok_or_else(|| invalid_config("committed mixer graph revision is unavailable"))?;
        self.begin_resolved_build(graph)
    }
}

/// Compile routing, PDC, clip storage, and callback buffers. Safe to run on a
/// background worker; must not touch controllers, winit, devices, or the active
/// graph.
pub fn compile_graph_build(input: GraphBuildInput) -> Result<CompiledGraphBuild> {
    let snapshot =
        compiled_graph_snapshot(&input.graph, input.build_generation, &input.plugin_slots);
    let source_graph = input.graph.clone();
    let runtime = Box::new(build_mixer_runtime(
        input.graph,
        input.build_generation,
        input.transport,
        input.input_peaks,
        &input.plugin_slots,
    )?);
    Ok(CompiledGraphBuild {
        runtime,
        snapshot,
        source_graph,
    })
}

impl AudioEngine {
    pub(super) fn latest_build_generation(&self) -> u64 {
        self.next_build_generation
            .load(Ordering::Acquire)
            .saturating_sub(1)
    }

    #[cfg(any(test, feature = "bench-internals", feature = "test-support"))]
    pub fn latest_build_generation_for_test(&self) -> u64 {
        self.latest_build_generation()
    }

    /// Queue a compiled runtime for block-boundary publication. Stale generations
    /// that lost to a newer build are discarded without publishing.
    pub fn publish_mixer_runtime(&self, built: CompiledGraphBuild) -> Result<PublishOutcome> {
        let build_generation = built.runtime.build_generation;
        if build_generation != self.latest_build_generation() {
            return Ok(PublishOutcome::Superseded);
        }
        let CompiledGraphBuild {
            mut runtime,
            snapshot,
            mut source_graph,
        } = built;
        let _transition = self
            .runtime_transition
            .lock()
            .map_err(|_| audio_error("audio runtime transition lock", "poisoned"))?;
        let mut last_graph = self
            .last_native_graph
            .lock()
            .map_err(|_| audio_error("last mixer graph lock", "poisoned"))?;
        let mut guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        if build_generation != self.latest_build_generation() {
            return Ok(PublishOutcome::Superseded);
        }
        if let Some(current_graph) = last_graph.as_ref() {
            if source_graph.generation < current_graph.generation {
                return Ok(PublishOutcome::Superseded);
            }
            // Dynamic latency rebuilds retain the project generation. Preserve any
            // newer realtime bypass preview that arrived while such a build was in
            // flight, so publication cannot resurrect the stale enabled state.
            if source_graph.generation == current_graph.generation {
                for channel in &mut source_graph.channels {
                    if let Some(current) = current_graph
                        .channels
                        .iter()
                        .find(|value| value.id == channel.id)
                    {
                        channel.gain_db = current.gain_db;
                        channel.pan = current.pan;
                        channel.muted = current.muted;
                        channel.soloed = current.soloed;
                        if let Some(index) = runtime.graph.channel_index(&channel.id) {
                            let _ = runtime
                                .graph
                                .preview_channel_gain(index, channel.gain_db as f32);
                            let _ = runtime.graph.preview_channel_pan(index, channel.pan as f32);
                            let _ = runtime.graph.preview_channel_muted(index, channel.muted);
                            let _ = runtime.graph.preview_channel_soloed(index, channel.soloed);
                        }
                    }
                }
                for send in &mut source_graph.sends {
                    if let Some(current) =
                        current_graph.sends.iter().find(|value| value.id == send.id)
                    {
                        send.level_db = current.level_db;
                        send.enabled = current.enabled;
                        if let Some(index) = runtime.graph.send_index(&send.id) {
                            let _ = runtime
                                .graph
                                .preview_send_level(index, send.level_db as f32);
                            let _ = runtime.graph.preview_send_enabled(index, send.enabled);
                        }
                    }
                }
                for plugin in &mut source_graph.plugins {
                    let Some(current_plugin) = current_graph
                        .plugins
                        .iter()
                        .find(|candidate| candidate.instance_id == plugin.instance_id)
                    else {
                        continue;
                    };
                    plugin.enabled = current_plugin.enabled;
                    runtime.set_plugin_enabled(&plugin.instance_id, plugin.enabled);
                }
            }
        }
        if let Some(engine) = guard.as_mut() {
            Self::validate_session_sample_rate(engine.metrics.sample_rate, runtime.sample_rate)?;
            engine.reclaim_retired_mixers();
            engine.meter_bank = Arc::clone(&runtime.meter_bank);
            engine
                .commands
                .try_push(EngineCommand::LoadMixer(runtime))
                .map_err(|_| audio_error("mixer control queue", "full"))?;
        } else {
            *self
                .pending_mixer
                .lock()
                .map_err(|_| audio_error("pending mixer lock", "poisoned"))? = Some(runtime);
        }
        *last_graph = Some(source_graph);
        if let Ok(mut snapshots) = self.compiled_graph_snapshots.lock() {
            snapshots.insert(build_generation, snapshot);
            while snapshots.len() > 16 {
                let Some(oldest) = snapshots.keys().next().copied() else {
                    break;
                };
                snapshots.remove(&oldest);
            }
        }
        Ok(PublishOutcome::Published)
    }

    /// Synchronous build+publish helper for the MessagePack compatibility path.
    pub fn load_mixer_graph(&self, graph: &LiveMixerGraph, revision: u64) -> Result<()> {
        let input = self.begin_graph_build(graph, revision)?;
        self.publish_build(input)
    }

    fn publish_build(&self, input: GraphBuildInput) -> Result<()> {
        let built = compile_graph_build(input)?;
        match self.publish_mixer_runtime(built)? {
            PublishOutcome::Published | PublishOutcome::Superseded => Ok(()),
        }
    }

    /// Mutate the last native graph's plug-in timing. Returns a replacement graph
    /// when a rebuild is required.
    pub fn apply_plugin_timing(
        &self,
        instance_id: &str,
        latency_samples: u32,
        tail_samples: Option<u32>,
    ) -> Result<Option<ResolvedMixerGraph>> {
        let mut guard = self
            .last_native_graph
            .lock()
            .map_err(|_| audio_error("last mixer graph lock", "poisoned"))?;
        let Some(graph) = guard.as_mut() else {
            return Ok(None);
        };
        let Some(plugin) = graph
            .plugins
            .iter_mut()
            .find(|plugin| plugin.instance_id == instance_id)
        else {
            return Ok(None);
        };
        if plugin.latency_samples == latency_samples && plugin.tail_samples == tail_samples {
            return Ok(None);
        }
        plugin.latency_samples = latency_samples;
        plugin.tail_samples = tail_samples;
        Ok(Some(graph.clone()))
    }

    pub(super) fn plugin_slots(&self) -> Result<HashMap<String, AudioPluginProcessorHandle>> {
        self.plugin_slots
            .lock()
            .map(|slots| slots.clone())
            .map_err(|_| audio_error("plugin slot lock", "poisoned"))
    }

    /// Replaces the plug-in endpoints the next build resolves against.
    pub fn set_plugin_processors(&self, slots: HashMap<String, AudioPluginProcessorHandle>) {
        if let Ok(mut guard) = self.plugin_slots.lock() {
            *guard = slots;
        }
    }

    /// Replaces one plug-in endpoint and returns a same-revision graph for
    /// transactional retirement or reactivation.
    pub fn replace_plugin_processor(
        &self,
        instance_id: &str,
        processor: Option<heron_audio_plugin::AudioPluginProcessorHandle>,
    ) -> Result<Option<ResolvedMixerGraph>> {
        {
            let mut slots = self
                .plugin_slots
                .lock()
                .map_err(|_| audio_error("plugin slot lock", "poisoned"))?;
            match processor {
                Some(handle) => {
                    slots.insert(instance_id.to_owned(), handle);
                }
                None => {
                    slots.remove(instance_id);
                }
            }
        }
        let guard = self
            .last_native_graph
            .lock()
            .map_err(|_| audio_error("last mixer graph lock", "poisoned"))?;
        let Some(graph) = guard.as_ref() else {
            return Ok(None);
        };
        if !graph
            .plugins
            .iter()
            .any(|plugin| plugin.instance_id == instance_id)
        {
            return Ok(None);
        }
        Ok(Some(graph.clone()))
    }

    pub fn preview_mixer_parameter(&self, preview: MixerParameterPreview) -> Result<()> {
        let plugin_enabled = (preview.target == "plugin" && preview.parameter == "enabled")
            .then_some(preview.value >= 0.5);
        let command = RealtimeParameterCommand::from_preview(preview)?;
        let _transition = self
            .runtime_transition
            .lock()
            .map_err(|_| audio_error("audio runtime transition lock", "poisoned"))?;
        let mut last_graph = self
            .last_native_graph
            .lock()
            .map_err(|_| audio_error("last mixer graph lock", "poisoned"))?;
        let mut guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        if let Some(engine) = guard.as_mut() {
            engine
                .commands
                .try_push(EngineCommand::Preview(command))
                .map_err(|_| audio_error("mixer control queue", "full"))?;
        } else if let Some(runtime) = self
            .pending_mixer
            .lock()
            .map_err(|_| audio_error("pending mixer lock", "poisoned"))?
            .as_mut()
        {
            runtime.handle_command(EngineCommand::Preview(command));
        }
        if let Some(enabled) = plugin_enabled
            && let Some(graph) = last_graph.as_mut()
            && let Some(plugin) = graph
                .plugins
                .iter_mut()
                .find(|plugin| plugin.instance_id == command.id())
        {
            plugin.enabled = enabled;
        }
        if let Some(graph) = last_graph.as_mut() {
            if let Some(channel) = graph
                .channels
                .iter_mut()
                .find(|value| value.id == command.id())
            {
                match command.parameter {
                    super::RealtimeParameter::ChannelGain => {
                        channel.gain_db = f64::from(command.value)
                    }
                    super::RealtimeParameter::ChannelPan => channel.pan = f64::from(command.value),
                    super::RealtimeParameter::ChannelMuted => channel.muted = command.value >= 0.5,
                    super::RealtimeParameter::ChannelSoloed => {
                        channel.soloed = command.value >= 0.5
                    }
                    _ => {}
                }
            }
            if let Some(send) = graph
                .sends
                .iter_mut()
                .find(|value| value.id == command.id())
            {
                match command.parameter {
                    super::RealtimeParameter::SendLevel => send.level_db = f64::from(command.value),
                    super::RealtimeParameter::SendEnabled => send.enabled = command.value >= 0.5,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    pub fn start_asset_audition(&self, path: &str, hardware_outputs: [u32; 2]) -> Result<()> {
        self.start_media_audition(path, None, hardware_outputs)
    }

    pub fn start_media_audition(
        &self,
        path: &str,
        range: Option<&MediaFileRange>,
        hardware_outputs: [u32; 2],
    ) -> Result<()> {
        let sample_rate = {
            let guard = self
                .running
                .lock()
                .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
            guard
                .as_ref()
                .ok_or_else(|| invalid_config("audio engine must be running before audition"))?
                .metrics
                .sample_rate
        };
        let command = prepare_audition_command(path, range, sample_rate, hardware_outputs)?;
        let mut guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        let engine = guard
            .as_mut()
            .ok_or_else(|| invalid_config("audio engine stopped before audition was ready"))?;
        Self::validate_session_sample_rate(engine.metrics.sample_rate, sample_rate)?;
        engine.reclaim_retired_auditions();
        engine
            .commands
            .try_push(command)
            .map_err(|_| audio_error("audition control queue", "full"))?;
        Ok(())
    }

    pub fn stop_asset_audition(&self) -> Result<()> {
        let mut guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        let engine = guard
            .as_mut()
            .ok_or_else(|| invalid_config("audio engine must be running before audition"))?;
        engine.reclaim_retired_auditions();
        engine
            .commands
            .try_push(EngineCommand::StopAudition)
            .map_err(|_| audio_error("audition control queue", "full"))?;
        Ok(())
    }

    pub fn mixer_snapshot(&self) -> Result<MixerSnapshot> {
        let guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        Ok(MixerSnapshot {
            meters: guard.as_ref().map_or_else(Vec::new, |engine| {
                engine
                    .meter_bank
                    .channels
                    .iter()
                    .map(MeterAtomics::snapshot)
                    .collect()
            }),
        })
    }

    pub fn transport_command(
        &self,
        kind: String,
        position_frames: Option<i64>,
        loop_enabled: Option<bool>,
        loop_start_tick: Option<i64>,
        loop_end_tick: Option<i64>,
    ) -> Result<TransportSnapshot> {
        let mut guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        let engine = guard
            .as_mut()
            .ok_or_else(|| invalid_config("audio engine must be running before transport"))?;
        let position = position_frames.unwrap_or(0).max(0) as u64;
        if kind == "set-loop" {
            let range = match (loop_start_tick, loop_end_tick) {
                (Some(start), Some(end)) if start >= 0 && end > start => {
                    Some((start as u64, end as u64))
                }
                (None, None) => None,
                _ => {
                    return Err(invalid_config(
                        "loop range must have increasing non-negative ticks",
                    ));
                }
            };
            engine
                .transport
                .loop_enabled
                .store(false, Ordering::Release);
            if let Some((start, end)) = range {
                engine
                    .transport
                    .loop_start_tick
                    .store(start, Ordering::Relaxed);
                engine.transport.loop_end_tick.store(end, Ordering::Relaxed);
                engine
                    .transport
                    .loop_has_range
                    .store(true, Ordering::Release);
            } else {
                engine
                    .transport
                    .loop_has_range
                    .store(false, Ordering::Release);
            }
            engine
                .transport
                .loop_enabled
                .store(loop_enabled.unwrap_or(false), Ordering::Release);
            return Ok(engine.transport.snapshot());
        }
        let command = match kind.as_str() {
            "clear-meter-clips" => EngineCommand::ClearMeterClips,
            "play" => EngineCommand::Transport(TransportAction::Play, position),
            "pause" => EngineCommand::Transport(TransportAction::Pause, position),
            "stop" => EngineCommand::Transport(TransportAction::Stop, position),
            "seek" => EngineCommand::Transport(TransportAction::Seek, position),
            "record" => {
                EngineCommand::Transport(TransportAction::Record { count_in: false }, position)
            }
            "record-count-in" => {
                EngineCommand::Transport(TransportAction::Record { count_in: true }, position)
            }
            _ => return Err(invalid_config("unknown transport command")),
        };
        engine
            .commands
            .try_push(command)
            .map_err(|_| audio_error("mixer control queue", "full"))?;
        Ok(engine.transport.snapshot())
    }

    pub fn transport_clock_handle(&self) -> Result<TransportClockHandle> {
        let guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        let engine = guard
            .as_ref()
            .ok_or_else(|| invalid_config("audio engine is not running"))?;
        Ok(TransportClockHandle {
            state: Arc::clone(&engine.transport.state),
            position_frames: Arc::clone(&engine.transport.position_frames),
            position_ticks: Arc::clone(&engine.transport.position_ticks),
            recording_state: TRANSPORT_RECORDING,
        })
    }

    pub fn transport_snapshot(&self) -> Result<TransportSnapshot> {
        let guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        Ok(guard.as_ref().map_or(
            TransportSnapshot {
                state: "stopped".to_owned(),
                position_frames: 0,
                position_ticks: 0,
                sample_rate: 0,
                effective_bpm: None,
                clock_source: "internal".to_owned(),
                waiting_for: None,
                loop_enabled: false,
                loop_start_tick: None,
                loop_end_tick: None,
            },
            |engine| engine.transport.snapshot(),
        ))
    }

    pub fn heartbeat_snapshot(&self) -> (u64, String) {
        // Heartbeat is the helper's last-resort liveness path. It must not wait behind a driver or
        // graph transition that owns the runtime state lock, otherwise a healthy-but-busy helper is
        // misclassified as crashed and restarted with every plug-in bypassed.
        let guard = match self.running.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return (0, "transitioning".to_owned()),
            Err(TryLockError::Poisoned(_)) => return (0, "error".to_owned()),
        };
        guard.as_ref().map_or((0, "stopped".to_owned()), |engine| {
            (
                engine.metrics.callback_generation.load(Ordering::Acquire),
                engine.transport.snapshot().state,
            )
        })
    }

    /// Drops graph generations that the audio callback has finished using.
    ///
    /// Callers must run this on a control thread. Destructors can release plug-in processor leases and
    /// are therefore intentionally kept out of the real-time callback.
    pub fn reclaim_retired_graphs(&self) -> Result<usize> {
        let mut guard = self
            .running
            .lock()
            .map_err(|_| audio_error("audio engine lock", "poisoned"))?;
        Ok(guard
            .as_mut()
            .map_or(0, RunningAudioEngine::reclaim_retired_mixers))
    }

    #[cfg(any(test, feature = "bench-internals", feature = "test-support"))]
    pub fn set_last_native_graph_for_test(&self, graph: Option<ResolvedMixerGraph>) {
        *self
            .last_native_graph
            .lock()
            .expect("last mixer graph lock") = graph;
    }

    #[cfg(any(test, feature = "bench-internals", feature = "test-support"))]
    pub fn last_native_graph_generation_for_test(&self) -> Option<u64> {
        self.last_native_graph
            .lock()
            .ok()
            .and_then(|graph| graph.as_ref().map(|graph| graph.generation))
    }

    pub fn published_graph_generation(&self) -> u64 {
        self.running
            .lock()
            .ok()
            .and_then(|engine| {
                engine.as_ref().map(|engine| {
                    engine
                        .metrics
                        .published_graph_generation
                        .load(Ordering::Acquire)
                })
            })
            .unwrap_or(0)
    }

    /// An accepted graph waiting for the next audio-stream startup.
    pub fn pending_graph_build_generation(&self) -> Option<u64> {
        self.pending_mixer
            .lock()
            .ok()
            .and_then(|runtime| runtime.as_ref().map(|runtime| runtime.build_generation))
    }

    pub fn compiled_audio_graph_snapshot(&self) -> Option<CompiledAudioGraphSnapshot> {
        let build_generation = self
            .running
            .lock()
            .ok()
            .and_then(|engine| {
                engine.as_ref().map(|engine| {
                    engine
                        .metrics
                        .published_graph_build_generation
                        .load(Ordering::Acquire)
                })
            })
            .unwrap_or(0);
        if build_generation == 0 {
            return None;
        }
        self.compiled_graph_snapshots
            .lock()
            .ok()
            .and_then(|snapshots| snapshots.get(&build_generation).cloned())
    }
}

pub(super) fn prepare_audition_command(
    path: &str,
    range: Option<&MediaFileRange>,
    sample_rate: u32,
    hardware_outputs: [u32; 2],
) -> Result<EngineCommand> {
    let outputs = hardware_outputs.map(|channel| {
        channel
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
            .filter(|index| *index < MAX_OUTPUT_CHANNELS)
            .ok_or_else(|| invalid_config("audition hardware output is unavailable"))
    });
    let [left, right] = outputs;
    let left = left?;
    let right = right?;
    let (samples, length) = prepare_clip_samples(path, range, sample_rate, 0)?;
    Ok(EngineCommand::StartAudition(Box::new(AuditionPlayback {
        samples,
        length,
        cursor: 0,
        hardware_outputs: [left, right],
    })))
}
