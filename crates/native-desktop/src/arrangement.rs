use crate::{audio::AudioSession, document::Snapshot};
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, GRAPH_PROTOCOL_VERSION, GraphDeploymentSnapshot,
    GraphOperationOutcome, GraphTransactionRequest, GraphTransactionValue, LiveMixerChannel,
    LiveMixerClip, LiveMixerGraph, MediaFileRange, PrepareGraphRequest, ResourceKind, ResourceRef,
    RpcMutationMeta, RpcRequestMeta, RpcResult,
};
use heron_project_document::{Asset, Channel};

pub const PROJECT_SAMPLE_RATE: u32 = 48_000;

pub fn media_range(asset: &Asset) -> MediaFileRange {
    MediaFileRange {
        asset_id: asset.id.clone(),
        offset: asset.extent.offset,
        length: asset.extent.length,
    }
}

fn channel(
    channel: &Channel,
    channels: &[Channel],
    width: Option<bool>,
) -> Result<LiveMixerChannel, String> {
    let kind = channel.kind.as_str();
    if !matches!(kind, "audio" | "instrument" | "aux" | "master" | "output") {
        return Err(format!("Unknown channel kind {kind}"));
    }
    let lane = channel
        .output_id
        .as_deref()
        .and_then(heron_project_document::bus_lane);
    let target = channel
        .output_id
        .as_ref()
        .filter(|_| lane.is_none())
        .map(|id| {
            channels
                .iter()
                .find(|candidate| candidate.id == *id)
                .ok_or("Missing channel route")
        })
        .transpose()?;
    let output_bus = lane
        .or_else(|| target.and_then(|c| c.input_bus))
        .map(u32::from);
    let input_bus = channel.input_bus.map(u32::from);
    Ok(LiveMixerChannel {
        id: channel.id.clone(),
        name: channel.name.clone(),
        color: String::new(),
        kind: kind.into(),
        system_role: (channel.id == "metronome" && kind == "instrument")
            .then_some(heron_dsp_runtime::protocol::LiveMixerSystemRole::Metronome),
        gain_db: channel.gain_db,
        pan: channel.pan,
        muted: channel.muted,
        soloed: channel.soloed,
        output_channel_id: target.filter(|c| c.kind == "output").map(|c| c.id.clone()),
        output_bus,
        output_format: channel
            .output_id
            .as_ref()
            .map(|_| route_width(width, target.is_some_and(|t| t.kind == "output"))),
        record_armed: false,
        input_monitoring: false,
        midi_input_port_id: None,
        midi_input_port_name: None,
        midi_input_channel: None,
        input_source: input_bus.map(|_| "bus".into()),
        input_channels: input_bus
            .map(|b| {
                if channel.bus_stereo {
                    vec![b, b + 1]
                } else {
                    vec![b]
                }
            })
            .unwrap_or_default(),
        application_capture: None,
        hardware_output_channels: if kind == "output" { vec![1, 2] } else { vec![] },
    })
}

pub(crate) fn rescale(value: u64, source: u32, target: u32) -> Result<i64, String> {
    if source == 0 || target == 0 {
        return Err("Audio sample rate is zero".into());
    }
    i64::try_from((u128::from(value) * u128::from(target)).div_ceil(u128::from(source)))
        .map_err(|_| "Arrangement exceeds the engine's frame range".into())
}

fn route_width(
    width: Option<bool>,
    output: bool,
) -> heron_dsp_runtime::protocol::CompiledGraphSignalWidth {
    use heron_dsp_runtime::protocol::CompiledGraphSignalWidth::{Mono, Stereo};
    if width.unwrap_or(output) {
        Stereo
    } else {
        Mono
    }
}

pub fn graph(state: &Snapshot, sample_rate: u32) -> Result<LiveMixerGraph, String> {
    let mut channels = state
        .channels
        .iter()
        .map(|c| {
            channel(
                c,
                &state.channels,
                state.route_formats.outputs.get(&c.id).copied(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    for output in channels.iter_mut().filter(|c| c.kind == "output") {
        let first = u32::from(
            state
                .mixer_settings
                .hardware
                .get(&output.id)
                .copied()
                .unwrap_or(1),
        );
        output.hardware_output_channels = vec![first, first + 1];
    }
    for (channel, color) in channels.iter_mut().filter_map(|c| {
        state
            .mixer_settings
            .colors
            .get(&c.id)
            .map(|color| (c, color))
    }) {
        channel.color = format!("#{color:06x}");
    }
    for channel in channels.iter_mut().filter(|c| c.kind == "audio") {
        let mut input = state.inputs.get(&channel.id).cloned().unwrap_or_default();
        if let Some((_, width)) = state.armed_audio.iter().find(|(id, _)| id == &channel.id) {
            input.stereo = *width == 2;
            channel.record_armed = true;
        }
        channel.input_source = Some(
            if input.application.is_some() {
                "application"
            } else {
                "hardware"
            }
            .into(),
        );
        channel.input_channels = input.channels();
        channel.application_capture = input.application;
        channel.input_monitoring = input.monitoring;
    }
    for channel in channels
        .iter_mut()
        .filter(|c| c.kind == "instrument" && c.system_role.is_none())
    {
        let input = state.midi_input(&channel.id);
        channel.input_monitoring = input.monitoring;
        channel.midi_input_port_id = input.port_id;
        channel.midi_input_port_name = input.port_name;
        channel.midi_input_channel = input.channel;
    }
    for id in &state.armed_midi {
        channels
            .iter_mut()
            .find(|c| c.kind == "instrument" && c.id == *id)
            .ok_or("Select an instrument track for recording")?
            .record_armed = true;
    }
    if !["audio-1", "master", "output-1-2"]
        .iter()
        .all(|id| channels.iter().any(|ch| ch.id == *id))
    {
        return Err("Studio routing is incomplete".into());
    }
    let path = state
        .path
        .to_str()
        .ok_or("The audio engine requires a Unicode project path")?;
    let mut clips = Vec::with_capacity(state.clips.len());
    let mut end = 0;
    for clip in &state.clips {
        let asset = state
            .assets
            .iter()
            .find(|asset| asset.id == clip.asset_id)
            .ok_or("Missing clip asset")?;
        let start_frame = rescale(
            u64::try_from(clip.placement.start_frame).map_err(|_| "Negative clip position")?,
            PROJECT_SAMPLE_RATE,
            sample_rate,
        )?;
        let placement = &clip.placement;
        let convert = |frame| rescale(frame, asset.sample_rate, sample_rate);
        let source_offset_frames = convert(placement.source_offset)?;
        let source_end = placement
            .source_offset
            .checked_add(placement.length)
            .ok_or("Clip exceeds its source")?;
        let length_frames = convert(source_end)? - source_offset_frames;
        // A sub-sample region at a lower device rate contributes no audio.
        if length_frames == 0 {
            continue;
        }
        end = end.max(
            start_frame
                .checked_add(length_frames)
                .ok_or("Clip exceeds the engine's frame range")?,
        );
        clips.push(LiveMixerClip {
            id: clip.id.clone(),
            channel_id: placement.channel_id.clone(),
            start_frame,
            source_offset_frames,
            length_frames,
            fade_in_frames: convert(placement.fade_in)?.min(length_frames),
            fade_out_frames: convert(placement.fade_out)?.min(length_frames),
            path: path.into(),
            media_range: Some(media_range(asset)),
        });
    }
    let music = &state.musical;
    let map = heron_dsp_runtime::tempo::TempoMap::new(
        music.tempo_events.clone(),
        music.time_signature_events.clone(),
    )
    .map_err(|e| e.to_string())?;
    let audio_end = map
        .frame_to_tick(end as u64, sample_rate)
        .map_err(|e| e.to_string())?;
    let midi_end = music
        .midi_clips
        .iter()
        .map(|clip| clip.start_tick.saturating_add(clip.length_ticks))
        .max()
        .unwrap_or_default();
    Ok(LiveMixerGraph {
        sample_rate,
        project_end_tick: audio_end.max(midi_end).max(music.project_end_tick),
        latency_policy: Default::default(),
        channels,
        sends: state
            .sends
            .iter()
            .map(|send| {
                let target = state.channels.iter().find(|c| c.id == send.target);
                let lane = heron_project_document::bus_lane(&send.target)
                    .or_else(|| target.and_then(|c| c.input_bus));
                let output = target.filter(|c| c.kind == "output");
                if lane.is_none() && output.is_none() {
                    return Err("Missing Send destination".into());
                }
                Ok::<_, String>(heron_dsp_runtime::protocol::LiveMixerSend {
                    id: send.id.clone(),
                    source_channel_id: send.source.clone(),
                    target_channel_id: output.map(|c| c.id.clone()),
                    target_bus: lane.map(u32::from),
                    target_format: Some(route_width(
                        state.route_formats.sends.get(&send.id).copied(),
                        output.is_some(),
                    )),
                    enabled: send.settings.enabled,
                    tap: send.settings.tap,
                    level_db: send.settings.level_db,
                })
            })
            .collect::<Result<_, _>>()?,
        clips,
        plugins: vec![],
        midi_clips: music.midi_clips.clone(),
        tempo_events: music.tempo_events.clone(),
        time_signature_events: music.time_signature_events.clone(),
    })
}

async fn transact(
    audio: &AudioSession,
    command: ControlCommand,
) -> Result<GraphTransactionValue, String> {
    match audio.request(command).await? {
        ControlResult::GraphTransaction { result } => match *result {
            RpcResult::Success(success) => Ok(success.value),
            RpcResult::Failure(failure) => Err(format!(
                "{:?} ({})",
                failure.error.code, failure.error.correlation_id
            )),
        },
        _ => Err("Unexpected graph transaction response".into()),
    }
}

async fn observed(
    audio: &AudioSession,
    meta: &RpcRequestMeta,
) -> Result<GraphDeploymentSnapshot, String> {
    let mut query = meta.clone();
    query.request_id.push_str("-snapshot");
    query.expected_revision = None;
    query.mutation = None;
    match transact(
        audio,
        ControlCommand::GraphDeploymentSnapshot { meta: query },
    )
    .await?
    {
        GraphTransactionValue::Snapshot { snapshot } => Ok(snapshot),
        _ => Err("Missing graph deployment snapshot".into()),
    }
}

pub async fn deploy_graph(
    audio: &AudioSession,
    graph: LiveMixerGraph,
    project_id: String,
    operation: String,
) -> Result<(), String> {
    publish(audio, graph, project_id, operation, false).await
}

pub async fn deploy_live_graph(
    audio: &AudioSession,
    graph: LiveMixerGraph,
    project_id: String,
    operation: String,
) -> Result<(), String> {
    publish(audio, graph, project_id, operation, true).await
}

async fn publish(
    audio: &AudioSession,
    graph: LiveMixerGraph,
    project_id: String,
    operation: String,
    cut: bool,
) -> Result<(), String> {
    let epoch = audio.host.session_epoch().to_string();
    let mut meta = RpcRequestMeta {
        protocol_version: GRAPH_PROTOCOL_VERSION,
        request_id: operation.clone(),
        target: Some(ResourceRef {
            kind: ResourceKind::AudioEngine,
            id: "native-engine".into(),
            epoch: epoch.clone(),
            generation: 1,
        }),
        expected_revision: None,
        mutation: Some(RpcMutationMeta {
            operation_id: operation.clone(),
            idempotency_key: operation.clone(),
        }),
    };
    let current = observed(audio, &meta).await?;
    let base = current.committed_revision;
    let next = base.checked_add(1).ok_or("Graph revision exhausted")?;
    let project = ResourceRef {
        kind: ResourceKind::ProjectGraph,
        id: project_id,
        epoch: epoch.clone(),
        generation: 1,
    };
    meta.expected_revision = Some(base);
    let request = GraphTransactionRequest {
        helper_epoch: epoch.clone(),
        project_graph: project.clone(),
        base_revision: base,
    };
    let prepared = ControlCommand::PrepareGraph {
        meta: meta.clone(),
        request: Box::new(PrepareGraphRequest {
            helper_epoch: epoch,
            project_graph: project.clone(),
            base_revision: base,
            graph_revision: next,
            graph,
        }),
    };
    let result = async {
        if !matches!(
            transact(audio, prepared).await?,
            GraphTransactionValue::Prepared { .. }
        ) {
            return Err("Engine did not prepare the arrangement".into());
        }
        let activation = if cut {
            ControlCommand::ActivateGraphCut {
                meta: meta.clone(),
                request: request.clone(),
            }
        } else {
            ControlCommand::ActivateGraph {
                meta: meta.clone(),
                request: request.clone(),
            }
        };
        if !matches!(
            transact(audio, activation).await?,
            GraphTransactionValue::Activated { .. }
        ) {
            return Err("Engine did not activate the arrangement".into());
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        let snap = observed(audio, &meta).await?;
        if snap.last_operation.is_some_and(|op| {
            op.operation_id == operation && op.outcome == GraphOperationOutcome::Committed
        }) && snap.committed_revision == next
            && snap.committed_project_graph == Some(project)
        {
            return Ok(());
        }
        if snap
            .candidate
            .is_some_and(|candidate| candidate.operation_id == operation)
        {
            transact(audio, ControlCommand::AbortGraph { meta, request }).await?;
        }
        return Err(error);
    }
    Ok(())
}
#[cfg(test)]
mod playback_acceptance;
