use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    rc::Rc,
};

pub use heron_audio_plugin::AudioPluginProcessorHandle;
use heron_audio_plugin::ParameterTokenMap;
use heron_dsp_runtime::protocol::{
    BinaryPayload, ControlCommand, ControlResult, LiveMixerGraph, ParameterCommand,
    ParameterGesture, PluginAudioMode, PluginAuxInputConfiguration, PluginEditorPreference,
    PluginFailureStage, PluginParameter,
};
use heron_vst3_host::{
    AudioLayout, ClassId, HostError, HostResult, HostedPlugin, PlugView, PluginKind,
    Vst3HostRequest,
};

pub(crate) mod failures;
mod graph_instances;
mod instance;
mod transactions;

use failures::{
    candidate_error, diagnostic_error, invalid_argument, missing_instance, plugin_error,
};
use instance::{allocate_parameter_tokens, max_tail, vst3_input_index};

use crate::{
    ara::{AraCallbackBatch, AraDocument, AraFactoryHost},
    vst3_presentation_latency::calculate_presentation_latencies,
};

const HOST_REQUEST_CAPACITY: usize = 1_024;

pub struct Vst3Runtime {
    instances: HashMap<String, Instance>,
    retired_instances: Vec<GuardedInstance>,
    #[cfg(not(target_os = "macos"))]
    process_lifetime_guards: HashMap<String, Instance>,
    benchmark_lifetime_guards: Vec<GuardedInstance>,
    ara_factories: HashMap<(String, String), Rc<AraFactoryHost>>,
    next_runtime_handle: u32,
    next_ara_callback_sequence: u64,
    restart_failures: Vec<(String, HostError)>,
    pending_host_requests: VecDeque<(String, Vst3HostRequest)>,
    staged_graph_instances: HashMap<String, HashMap<String, Instance>>,
    rollback_graph_instances: HashMap<String, HashMap<String, Instance>>,
}

/// Opaque VST3 state used by host-owned editor compare and clipboard features.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorPluginState {
    pub component_state: Vec<u8>,
    pub controller_state: Vec<u8>,
}

struct GuardedInstance {
    instance_id: String,
    instance: Instance,
}

struct Instance {
    configuration: InstanceConfiguration,
    benchmark_configuration: Option<InstanceConfiguration>,
    ara: Option<AraDocument>,
    plugin: HostedPlugin,
    secondary: Option<HostedPlugin>,
    runtime_handle: u32,
    parameter_tokens: ParameterTokenMap<u32>,
    display_name: String,
    ara_document_state: Vec<u8>,
    aux_input_configs: Vec<PluginAuxInputConfiguration>,
}

#[derive(Clone, PartialEq)]
struct InstanceConfiguration {
    module_path: String,
    class_id: String,
    plugin_kind: String,
    audio_mode: PluginAudioMode,
    sample_rate_bits: u64,
    component_state: Vec<u8>,
    controller_state: Vec<u8>,
    ara_factory_class_id: Option<String>,
    ara_document_state: Vec<u8>,
    active_aux_inputs: Vec<PluginAuxInputConfiguration>,
}

struct LoadPluginRequest {
    instance_id: String,
    module_path: String,
    class_id: String,
    plugin_kind: String,
    audio_mode: PluginAudioMode,
    active_aux_inputs: Vec<PluginAuxInputConfiguration>,
    sample_rate: f64,
    component_state: Vec<u8>,
    controller_state: Vec<u8>,
    ara_factory_class_id: Option<String>,
    ara_document_state: Vec<u8>,
}

impl Default for Vst3Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Vst3Runtime {
    #[must_use]
    pub fn new() -> Self {
        Self {
            instances: HashMap::new(),
            retired_instances: Vec::new(),
            #[cfg(not(target_os = "macos"))]
            process_lifetime_guards: HashMap::new(),
            benchmark_lifetime_guards: Vec::new(),
            ara_factories: HashMap::new(),
            next_runtime_handle: 1,
            next_ara_callback_sequence: 0,
            restart_failures: Vec::new(),
            pending_host_requests: VecDeque::with_capacity(HOST_REQUEST_CAPACITY),
            staged_graph_instances: HashMap::new(),
            rollback_graph_instances: HashMap::new(),
        }
    }

    pub fn execute(&mut self, command: ControlCommand) -> ControlResult {
        match command {
            ControlCommand::LoadPlugin {
                instance_id,
                locator,
                plugin_kind,
                audio_mode,
                active_aux_inputs,
                sample_rate,
                state,
                ara_factory_class_id,
            } => {
                if locator.format != heron_dsp_runtime::protocol::PluginFormat::Vst3 {
                    return invalid_argument(
                        &instance_id,
                        PluginFailureStage::Initialize,
                        "plug-in locator is not VST3",
                    );
                }
                let chunk = |key: &str| {
                    state
                        .chunks
                        .iter()
                        .find(|chunk| chunk.key == key)
                        .map_or_else(|| Ok(Vec::new()), |chunk| inline_bytes(chunk.bytes.clone()))
                };
                let component_state = match chunk("component") {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        return invalid_argument(
                            &instance_id,
                            PluginFailureStage::Restore,
                            "component state was not materialized",
                        );
                    }
                };
                let controller_state = match chunk("controller") {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        return invalid_argument(
                            &instance_id,
                            PluginFailureStage::Restore,
                            "controller state was not materialized",
                        );
                    }
                };
                let ara_document_state = match chunk("ara-document") {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        return invalid_argument(
                            &instance_id,
                            PluginFailureStage::Restore,
                            "ARA state was not materialized",
                        );
                    }
                };
                self.load_plugin(LoadPluginRequest {
                    instance_id,
                    module_path: locator.artifact_path,
                    class_id: locator.native_id,
                    plugin_kind,
                    audio_mode,
                    active_aux_inputs,
                    sample_rate,
                    component_state,
                    controller_state,
                    ara_factory_class_id,
                    ara_document_state,
                })
            }
            ControlCommand::UnloadPlugin { instance_id } => self.unload_plugin(&instance_id),
            ControlCommand::PluginParameters { instance_id } => {
                self.plugin_parameters(&instance_id)
            }
            ControlCommand::SetPluginParameter {
                instance_id,
                parameter_key,
                value,
                gesture,
            } => match parameter_key
                .strip_prefix("vst3:")
                .and_then(|id| id.parse().ok())
            {
                Some(parameter_id) => {
                    self.set_parameter_plain(&instance_id, parameter_id, value, gesture)
                }
                None => invalid_argument(
                    &instance_id,
                    PluginFailureStage::Parameter,
                    "VST3 parameter key is invalid",
                ),
            },
            ControlCommand::SavePluginState { instance_id } => self.save_state(&instance_id),
            ControlCommand::OpenPluginEditor {
                instance_id,
                preference,
                ..
            } => self.editor_result(&instance_id, preference),
            ControlCommand::ClosePluginEditor { .. }
            | ControlCommand::ConfigurePluginEditorAppearance { .. }
            | ControlCommand::ApplyPluginEditorAction { .. }
            | ControlCommand::ResolvePluginSidechainRoute { .. } => ControlResult::Accepted,
            _ => invalid_argument(
                "",
                PluginFailureStage::Initialize,
                "command is not a VST3 runtime command",
            ),
        }
    }

    /// Remove a live instance from the UI registry.
    ///
    /// Instances with outstanding audio-graph leases move to `retired_instances`. The UI thread
    /// later reclaims them after the audio engine has retired the graph generation that owns the
    /// final lease.
    pub fn unload_plugin(&mut self, instance_id: &str) -> ControlResult {
        if let Some(instance) = self.instances.remove(instance_id) {
            if instance.has_outstanding_processor_leases() {
                self.retired_instances.push(GuardedInstance {
                    instance_id: instance_id.to_owned(),
                    instance,
                });
            } else {
                self.finish_unload(instance_id, instance);
            }
        }
        ControlResult::Accepted
    }

    /// Reclaims instances whose final audio-graph lease has been dropped.
    ///
    /// This must run on the VST3 UI thread because dropping an instance invokes controller and
    /// component teardown on their owning thread.
    pub fn reclaim_retired_instances(&mut self) -> usize {
        let retired = std::mem::take(&mut self.retired_instances);
        let mut reclaimed = 0;
        for guard in retired {
            if guard.instance.has_outstanding_processor_leases() {
                self.retired_instances.push(guard);
            } else {
                self.finish_unload(&guard.instance_id, guard.instance);
                reclaimed += 1;
            }
        }
        reclaimed
    }

    #[must_use]
    pub fn has_retired_instances(&self) -> bool {
        !self.retired_instances.is_empty()
    }

    #[cfg(target_os = "macos")]
    fn finish_unload(&mut self, _instance_id: &str, instance: Instance) {
        // Called on Electron main only after the final processor lease retires.
        // Retaining an initialized instance until process exit leaves Guitar
        // Rig's Qt objects alive during static QApplication teardown (#209).
        // Release controllers/components and pair bundleEntry with bundleExit
        // while the main loop and module-owned callback context are still live.
        drop(instance);
    }

    #[cfg(not(target_os = "macos"))]
    fn finish_unload(&mut self, instance_id: &str, instance: Instance) {
        let last_benchmark_instance = is_audio_benchmark_instance(instance_id)
            && !self
                .instances
                .keys()
                .any(|loaded_id| is_audio_benchmark_instance(loaded_id));
        if last_benchmark_instance {
            // Keep one non-graph instance alive until helper shutdown. Some VST3 modules use
            // process-global entrypoint state, and tearing down the final module while the helper
            // continues serving IPC can terminate the process before the unload reply is delivered.
            // Benchmark IDs are stable, so retain one exact configuration and reuse it later.
            if self.benchmark_lifetime_guards.iter().all(|guard| {
                guard.instance.benchmark_configuration != instance.benchmark_configuration
            }) {
                self.benchmark_lifetime_guards.push(GuardedInstance {
                    instance_id: instance_id.to_owned(),
                    instance,
                });
            }
        } else {
            let module_path = instance.configuration.module_path.clone();
            let module_still_loaded = self
                .instances
                .values()
                .any(|loaded| loaded.configuration.module_path == module_path);
            if !module_still_loaded {
                // Retain one instance per loaded module for the process lifetime. VST3 modules
                // may keep process-global entrypoint state, so unloading the final instance of
                // one artifact while instances from another artifact remain active is unsafe.
                // Additional instances from an already guarded module can be destroyed normally.
                self.process_lifetime_guards
                    .entry(module_path)
                    .or_insert(instance);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn retired_instance_count(&self) -> usize {
        self.retired_instances.len()
    }

    pub fn processor_handle(&self, instance_id: &str) -> Option<AudioPluginProcessorHandle> {
        self.instances
            .get(instance_id)
            .map(Instance::processor_handle)
    }

    pub fn processor_handles(&self) -> HashMap<String, AudioPluginProcessorHandle> {
        self.instances
            .iter()
            .map(|(id, instance)| (id.clone(), instance.processor_handle()))
            .collect()
    }

    pub fn create_view(&self, instance_id: &str) -> HostResult<PlugView> {
        self.instances
            .get(instance_id)
            .ok_or(HostError::InvalidArgument {
                operation: "VST3 instance is not loaded",
            })?
            .plugin
            .create_view()
    }

    pub fn display_name(&self, instance_id: &str) -> Option<&str> {
        self.instances
            .get(instance_id)
            .map(|instance| instance.display_name.as_str())
    }

    pub fn class_id(&self, instance_id: &str) -> Option<String> {
        self.instances
            .get(instance_id)
            .map(|instance| instance.plugin.class_id().to_string())
    }

    pub fn parameters(&self, instance_id: &str) -> HostResult<Vec<PluginParameter>> {
        let instance = self
            .instances
            .get(instance_id)
            .ok_or(HostError::InvalidArgument {
                operation: "VST3 instance is not loaded",
            })?;
        let parameters = instance.plugin.parameters()?;
        parameters
            .into_iter()
            .map(|parameter| {
                let runtime_token = instance.parameter_tokens.token(parameter.id).ok_or(
                    HostError::InvalidArgument {
                        operation: "VST3 parameter token table is stale",
                    },
                )?;
                Ok(PluginParameter {
                    parameter_key: format!("vst3:{}", parameter.id),
                    runtime_token,
                    title: parameter.title,
                    units: parameter.units,
                    step_count: parameter.step_count,
                    default_normalized: parameter.default_normalized,
                    normalized: parameter.normalized,
                    min_value: parameter.min_value,
                    max_value: parameter.max_value,
                    default_value: parameter.default_value,
                    value: parameter.value,
                    normalized_value: parameter.normalized,
                    module_path: String::new(),
                    read_only: parameter.read_only,
                    hidden: parameter.hidden,
                    stepped: parameter.stepped,
                    automatable: parameter.automatable,
                    bypass: parameter.bypass,
                    formatted: parameter.formatted,
                })
            })
            .collect()
    }

    pub fn format_parameter_value(
        &self,
        instance_id: &str,
        parameter_id: u32,
        normalized: f64,
    ) -> HostResult<String> {
        self.instances
            .get(instance_id)
            .ok_or(HostError::InvalidArgument {
                operation: "VST3 instance is not loaded",
            })?
            .plugin
            .format_parameter_value(parameter_id, normalized)
    }

    pub fn mark_editor_state_dirty(&mut self, instance_id: &str) {
        if self.instances.contains_key(instance_id) {
            push_pending_host_request(
                &mut self.pending_host_requests,
                instance_id.to_owned(),
                Vst3HostRequest::DirtyChanged(true),
            );
        }
    }

    #[cfg(target_os = "linux")]
    pub fn dispatch_editor_run_loop(
        &self,
        instance_id: &str,
        now: std::time::Instant,
    ) -> Option<std::time::Instant> {
        self.instances
            .get(instance_id)
            .and_then(|instance| instance.plugin.dispatch_run_loop(now))
    }

    pub fn editor_state(&self, instance_id: &str) -> HostResult<EditorPluginState> {
        let instance = self
            .instances
            .get(instance_id)
            .ok_or(HostError::InvalidArgument {
                operation: "VST3 instance is not loaded",
            })?;
        instance
            .plugin
            .save_state()
            .map(|(component_state, controller_state)| EditorPluginState {
                component_state,
                controller_state,
            })
    }

    pub fn restore_editor_state(
        &self,
        instance_id: &str,
        state: &EditorPluginState,
    ) -> HostResult<()> {
        let instance = self
            .instances
            .get(instance_id)
            .ok_or(HostError::InvalidArgument {
                operation: "VST3 instance is not loaded",
            })?;
        transactions::restore_editor_state(&instance.plugin, instance.secondary.as_ref(), state)
    }

    pub fn set_parameter_from_editor(
        &mut self,
        instance_id: &str,
        parameter_id: u32,
        normalized: f64,
        gesture: ParameterGesture,
    ) -> Result<(), Box<heron_dsp_runtime::protocol::RpcError>> {
        match self.set_parameter(instance_id, parameter_id, normalized, gesture) {
            ControlResult::Accepted => Ok(()),
            ControlResult::Error { error } => Err(Box::new(error)),
            _ => Err(Box::new(failures::plugin_rpc_error(
                Some(instance_id),
                PluginFailureStage::Parameter,
                &HostError::InvalidArgument {
                    operation: "unexpected VST3 parameter result",
                },
            ))),
        }
    }

    pub fn apply_parameter_command(&mut self, command: ParameterCommand) -> ControlResult {
        let instance_id = self.instances.iter().find_map(|(id, instance)| {
            (instance.runtime_handle == command.runtime_handle).then(|| id.clone())
        });
        match instance_id {
            Some(instance_id) => {
                let Some(parameter_id) = self.instances[&instance_id]
                    .parameter_tokens
                    .native_id(command.parameter_token)
                else {
                    return invalid_argument(
                        &instance_id,
                        PluginFailureStage::Parameter,
                        "VST3 parameter token is stale",
                    );
                };
                self.set_parameter_plain(&instance_id, parameter_id, command.value, command.gesture)
            }
            None => missing_instance("", PluginFailureStage::Parameter),
        }
    }

    pub fn take_timing_changes(&mut self) -> Vec<(String, u32, Option<u32>)> {
        let mut timing = Vec::new();
        for (id, instance) in &mut self.instances {
            let mut bus_activation_changed = false;
            let primary_host_requests = instance.plugin.take_host_requests();
            let secondary_host_requests = instance
                .secondary
                .as_ref()
                .map(HostedPlugin::take_host_requests)
                .unwrap_or_default();
            for request in
                merge_dual_mono_host_requests(primary_host_requests, secondary_host_requests)
            {
                if let Vst3HostRequest::BusActivation {
                    media_type,
                    direction,
                    index,
                    active,
                } = request
                {
                    match instance.set_bus_active(media_type, direction, index, active) {
                        Ok(()) => bus_activation_changed = true,
                        Err(error) => self.restart_failures.push((id.clone(), error)),
                    }
                } else {
                    push_pending_host_request(&mut self.pending_host_requests, id.clone(), request);
                }
            }
            let primary = instance.plugin.take_restart_requests();
            let secondary = instance
                .secondary
                .as_ref()
                .map(HostedPlugin::take_restart_requests)
                .unwrap_or_default();
            let request = primary | secondary;
            if request.is_empty() && !bus_activation_changed {
                continue;
            }
            if let Err(error) = instance.plugin.apply_restart_requests(primary) {
                self.restart_failures.push((id.clone(), error));
            }
            if let Some(secondary_plugin) = &mut instance.secondary
                && let Err(error) = secondary_plugin.apply_restart_requests(secondary)
            {
                self.restart_failures.push((id.clone(), error));
            }
            if bus_activation_changed
                || request.contains(heron_vst3_host::Vst3RestartRequest::LATENCY_CHANGED)
                || request.contains(heron_vst3_host::Vst3RestartRequest::IO_CHANGED)
            {
                timing.push((
                    id.clone(),
                    instance.latency_samples(),
                    instance.tail_samples(),
                ));
            }
        }
        timing
    }

    pub fn take_editor_parameter_gestures(
        &self,
    ) -> Vec<(String, Vec<heron_vst3_host::EditorParameterGesture>)> {
        self.instances
            .iter()
            .filter_map(|(instance_id, instance)| {
                let gestures = instance.plugin.take_editor_parameter_gestures();
                (!gestures.is_empty()).then(|| (instance_id.clone(), gestures))
            })
            .collect()
    }

    pub fn take_restart_failures(&mut self) -> Vec<(String, HostError)> {
        std::mem::take(&mut self.restart_failures)
    }

    pub fn take_host_requests(&mut self) -> Vec<(String, Vst3HostRequest)> {
        self.pending_host_requests.drain(..).collect()
    }

    pub fn flush_output_parameters(&mut self) -> Result<usize, String> {
        let mut applied = 0;
        for (instance_id, instance) in &mut self.instances {
            applied += instance
                .plugin
                .flush_output_parameters()
                .map_err(|error| format!("{instance_id}: {error}"))?;
            if let Some(secondary) = &mut instance.secondary {
                applied += secondary
                    .flush_output_parameters()
                    .map_err(|error| format!("{instance_id} (secondary): {error}"))?;
            }
        }
        Ok(applied)
    }

    pub fn sync_ara_graph(
        &mut self,
        graph: Option<&LiveMixerGraph>,
    ) -> Result<(), Box<heron_dsp_runtime::protocol::RpcError>> {
        for (instance_id, instance) in &mut self.instances {
            let Instance { ara, plugin, .. } = instance;
            if let Some(ara) = ara
                && !ara.offline
            {
                plugin
                    .with_processing_paused(|| ara.sync_live_graph(graph))
                    .map_err(|error| {
                        failures::uncertain_diagnostic_rpc_error(
                            instance_id,
                            PluginFailureStage::Ara,
                            "sync ARA graph",
                            error,
                        )
                    })?;
            }
        }
        Ok(())
    }

    /// Only the private processors supplied by this offline request receive its
    /// media regions. An active playback document cannot be lent to a renderer.
    pub(super) fn sync_offline_ara_graph(
        &mut self,
        graph: &LiveMixerGraph,
        playing: Option<&LiveMixerGraph>,
    ) -> Result<(), Box<heron_dsp_runtime::protocol::RpcError>> {
        for slot in &graph.plugins {
            let Some(Instance {
                ara: Some(ara),
                plugin,
                ..
            }) = self.instances.get_mut(&slot.instance_id)
            else {
                continue;
            };
            if playing.is_some_and(|g| g.plugins.iter().any(|p| p.instance_id == slot.instance_id))
            {
                return Err(Box::new(failures::diagnostic_rpc_error(
                    Some(&slot.instance_id),
                    PluginFailureStage::Ara,
                    "prepare offline ARA graph",
                    "offline render requires a private ARA plug-in instance",
                )));
            }
            if !ara.offline {
                plugin
                    .with_processing_paused(|| ara.sync_live_graph(Some(graph)))
                    .map_err(|error| {
                        Box::new(failures::uncertain_diagnostic_rpc_error(
                            &slot.instance_id,
                            PluginFailureStage::Ara,
                            "prepare offline ARA graph",
                            error,
                        ))
                    })?;
                ara.offline = true;
            }
        }
        Ok(())
    }

    pub fn sync_presentation_latencies(
        &mut self,
        graph: Option<&LiveMixerGraph>,
        input_device_samples: u32,
        output_pipeline_samples: u32,
    ) -> Result<(), String> {
        let latencies = graph
            .map(|graph| {
                calculate_presentation_latencies(
                    graph,
                    input_device_samples,
                    output_pipeline_samples,
                )
            })
            .transpose()?
            .unwrap_or_default();
        for (instance_id, instance) in &self.instances {
            let latency = latencies.get(instance_id).copied().unwrap_or_default();
            instance
                .plugin
                .set_presentation_latency(latency.input_samples, latency.output_samples)
                .map_err(|error| format!("{instance_id}: {error}"))?;
            if let Some(secondary) = &instance.secondary {
                secondary
                    .set_presentation_latency(latency.input_samples, latency.output_samples)
                    .map_err(|error| format!("{instance_id} (secondary): {error}"))?;
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn has_ara_documents(&self) -> bool {
        self.instances
            .values()
            .any(|instance| instance.ara.is_some())
    }

    pub(crate) fn poll_ara_callbacks(
        &mut self,
        include_model_events: bool,
    ) -> Vec<AraCallbackBatch> {
        let callback_sequence = &mut self.next_ara_callback_sequence;
        self.instances
            .values_mut()
            .filter_map(|instance| {
                instance
                    .ara
                    .as_mut()
                    .filter(|a| !a.offline)
                    .map(|document| {
                        document.poll_host_callbacks(include_model_events, callback_sequence)
                    })
            })
            .collect()
    }

    fn load_plugin(&mut self, request: LoadPluginRequest) -> ControlResult {
        let configuration = InstanceConfiguration::from_request(&request);
        let benchmark_configuration =
            is_audio_benchmark_instance(&request.instance_id).then(|| configuration.clone());
        let LoadPluginRequest {
            instance_id,
            module_path,
            class_id,
            plugin_kind,
            audio_mode,
            active_aux_inputs,
            sample_rate,
            component_state,
            controller_state,
            ara_factory_class_id,
            ara_document_state,
        } = request;
        if let Some(instance) = self.instances.get(&instance_id) {
            return ControlResult::PluginLoaded {
                runtime_handle: instance.runtime_handle,
                latency_samples: instance.latency_samples(),
                tail_samples: instance.tail_samples(),
            };
        }
        if let Some(index) = self.benchmark_lifetime_guards.iter().position(|guard| {
            guard.instance_id == instance_id
                && guard.instance.benchmark_configuration == benchmark_configuration
        }) {
            let guard = self.benchmark_lifetime_guards.swap_remove(index);
            let runtime_handle = guard.instance.runtime_handle;
            let latency_samples = guard.instance.latency_samples();
            let tail_samples = guard.instance.tail_samples();
            self.instances.insert(instance_id, guard.instance);
            return ControlResult::PluginLoaded {
                runtime_handle,
                latency_samples,
                tail_samples,
            };
        }
        let class_id = match class_id.parse::<ClassId>() {
            Ok(class_id) => class_id,
            Err(error) => {
                return plugin_error(&instance_id, PluginFailureStage::Initialize, &error);
            }
        };
        let kind = match plugin_kind.as_str() {
            "effect" => PluginKind::Effect,
            "instrument" => PluginKind::Instrument,
            _ => {
                return invalid_argument(
                    &instance_id,
                    PluginFailureStage::Initialize,
                    "unsupported VST3 plugin kind",
                );
            }
        };
        let layout = match audio_mode {
            PluginAudioMode::Mono | PluginAudioMode::DualMono => AudioLayout::Mono,
            PluginAudioMode::MonoToStereo => AudioLayout::MonoToStereo,
            PluginAudioMode::Stereo => AudioLayout::Stereo,
        };
        let Some(active_aux_bus_indices) = active_aux_inputs
            .iter()
            .map(|input| vst3_input_index(&input.input_port_key))
            .collect::<Option<Vec<_>>>()
        else {
            return invalid_argument(
                &instance_id,
                PluginFailureStage::Initialize,
                "VST3 input port key is invalid",
            );
        };
        if kind == PluginKind::Instrument
            && matches!(
                audio_mode,
                PluginAudioMode::MonoToStereo | PluginAudioMode::DualMono
            )
        {
            return crate::plugin_capability_error_result(
                "unsupported instrument audio mode",
                "audio_mode",
            );
        }
        if ara_factory_class_id.is_some() && audio_mode == PluginAudioMode::DualMono {
            return crate::plugin_capability_error_result(
                "ARA plug-ins do not support the dual-mono hosting mode",
                "audio_mode",
            );
        }
        let (plugin, ara) = match ara_factory_class_id {
            Some(factory_class_id) => {
                let factory_key = (module_path.clone(), factory_class_id.clone());
                let parsed_factory_class_id = match factory_class_id.parse::<ClassId>() {
                    Ok(class_id) => class_id,
                    Err(error) => {
                        return plugin_error(&instance_id, PluginFailureStage::Initialize, &error);
                    }
                };
                let shared_factory = self.ara_factories.get(&factory_key).cloned();
                let ara_instance_id = instance_id.clone();
                let initial_archive = ara_document_state.clone();
                match HostedPlugin::create_with_layout_aux_and_hook(
                    &module_path,
                    class_id,
                    sample_rate,
                    kind,
                    layout,
                    &active_aux_bus_indices,
                    move |module, component| {
                        let factory = match shared_factory {
                            Some(factory) => factory,
                            None => AraFactoryHost::create(module, parsed_factory_class_id)?,
                        };
                        let document = AraDocument::create(
                            ara_instance_id,
                            component,
                            Rc::clone(&factory),
                            initial_archive,
                        )?;
                        Ok((document, factory))
                    },
                ) {
                    Ok((mut plugin, (ara, factory))) => {
                        plugin.use_ara_document_archive();
                        self.ara_factories.entry(factory_key).or_insert(factory);
                        (plugin, Some(ara))
                    }
                    Err(error) => {
                        return plugin_error(&instance_id, PluginFailureStage::Initialize, &error);
                    }
                }
            }
            None => match HostedPlugin::create_with_layout_and_aux_inputs(
                &module_path,
                class_id,
                sample_rate,
                kind,
                layout,
                &active_aux_bus_indices,
            ) {
                Ok(plugin) => (plugin, None),
                Err(error) => {
                    return plugin_error(&instance_id, PluginFailureStage::Initialize, &error);
                }
            },
        };
        let secondary = if audio_mode == PluginAudioMode::DualMono {
            match HostedPlugin::create_with_layout_and_aux_inputs(
                &module_path,
                class_id,
                sample_rate,
                kind,
                AudioLayout::Mono,
                &active_aux_bus_indices,
            ) {
                Ok(plugin) => Some(plugin),
                Err(error) => {
                    return plugin_error(&instance_id, PluginFailureStage::Initialize, &error);
                }
            }
        } else {
            None
        };
        if (!component_state.is_empty() || !controller_state.is_empty())
            && let Err(error) = plugin.restore_state(&component_state, &controller_state)
        {
            return candidate_error(&instance_id, PluginFailureStage::Restore, &error);
        }
        if let Some(secondary) = &secondary
            && (!component_state.is_empty() || !controller_state.is_empty())
            && let Err(error) = secondary.restore_state(&component_state, &controller_state)
        {
            return candidate_error(&instance_id, PluginFailureStage::Restore, &error);
        }
        if let Some(secondary) = &secondary {
            plugin.mirror_parameters_to(secondary);
        }
        let latency_samples = secondary
            .as_ref()
            .map_or(plugin.latency_samples(), |secondary| {
                plugin.latency_samples().max(secondary.latency_samples())
            });
        let tail_samples = secondary.as_ref().map_or_else(
            || plugin.tail_samples(),
            |secondary| max_tail(plugin.tail_samples(), secondary.tail_samples()),
        );
        let runtime_handle = self.next_runtime_handle;
        self.next_runtime_handle = self.next_runtime_handle.wrapping_add(1).max(1);
        let parameter_tokens = match allocate_parameter_tokens(&plugin) {
            Ok(tokens) => tokens,
            Err(error) => {
                return plugin_error(&instance_id, PluginFailureStage::Initialize, &error);
            }
        };
        let display_name = Path::new(&module_path)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("VST3 plug-in")
            .to_owned();
        self.instances.insert(
            instance_id,
            Instance {
                configuration,
                benchmark_configuration,
                ara,
                plugin,
                secondary,
                runtime_handle,
                parameter_tokens,
                display_name,
                ara_document_state,
                aux_input_configs: active_aux_inputs,
            },
        );
        ControlResult::PluginLoaded {
            runtime_handle,
            latency_samples,
            tail_samples,
        }
    }

    fn plugin_parameters(&self, instance_id: &str) -> ControlResult {
        if !self.instances.contains_key(instance_id) {
            return missing_instance(instance_id, PluginFailureStage::Parameter);
        }
        match self.parameters(instance_id) {
            Ok(parameters) => ControlResult::PluginParameters { parameters },
            Err(error) => plugin_error(instance_id, PluginFailureStage::Parameter, &error),
        }
    }

    fn set_parameter(
        &mut self,
        instance_id: &str,
        parameter_id: u32,
        normalized: f64,
        gesture: ParameterGesture,
    ) -> ControlResult {
        let Some(instance) = self.instances.get(instance_id) else {
            return missing_instance(instance_id, PluginFailureStage::Parameter);
        };
        if gesture == ParameterGesture::Begin {
            return ControlResult::Accepted;
        }
        let primary_result = instance.plugin.set_parameter(
            parameter_id,
            normalized,
            gesture == ParameterGesture::End,
        );
        if let Err(error) = primary_result {
            return plugin_error(instance_id, PluginFailureStage::Parameter, &error);
        }
        if gesture == ParameterGesture::Perform {
            push_pending_host_request(
                &mut self.pending_host_requests,
                instance_id.to_owned(),
                Vst3HostRequest::DirtyChanged(true),
            );
        }
        ControlResult::Accepted
    }

    fn set_parameter_plain(
        &mut self,
        instance_id: &str,
        parameter_id: u32,
        value: f64,
        gesture: ParameterGesture,
    ) -> ControlResult {
        let Some(instance) = self.instances.get(instance_id) else {
            return missing_instance(instance_id, PluginFailureStage::Parameter);
        };
        if gesture == ParameterGesture::Begin {
            return ControlResult::Accepted;
        }
        if !value.is_finite() {
            return invalid_argument(
                instance_id,
                PluginFailureStage::Parameter,
                "VST3 parameter value is invalid",
            );
        }
        if let Err(error) = instance.plugin.set_parameter_plain(
            parameter_id,
            value,
            gesture == ParameterGesture::End,
        ) {
            return plugin_error(instance_id, PluginFailureStage::Parameter, &error);
        }
        if gesture == ParameterGesture::Perform {
            push_pending_host_request(
                &mut self.pending_host_requests,
                instance_id.to_owned(),
                Vst3HostRequest::DirtyChanged(true),
            );
        }
        ControlResult::Accepted
    }

    fn save_state(&mut self, instance_id: &str) -> ControlResult {
        let Some(instance) = self.instances.get_mut(instance_id) else {
            return missing_instance(instance_id, PluginFailureStage::StateSave);
        };
        let ara_document_state = match &mut instance.ara {
            Some(ara) => match instance
                .plugin
                .with_processing_paused(|| ara.save_archive())
            {
                Ok(archive) => archive,
                Err(error) => {
                    return diagnostic_error(
                        instance_id,
                        PluginFailureStage::Ara,
                        "save ARA archive",
                        error,
                    );
                }
            },
            None => instance.ara_document_state.clone(),
        };
        match instance.plugin.save_state() {
            Ok((component_state, controller_state)) => ControlResult::PluginState {
                state: heron_dsp_runtime::protocol::PluginStateEnvelope {
                    version: 1,
                    chunks: vec![
                        heron_dsp_runtime::protocol::PluginStateChunk {
                            key: "component".to_owned(),
                            bytes: BinaryPayload::inline(component_state),
                        },
                        heron_dsp_runtime::protocol::PluginStateChunk {
                            key: "controller".to_owned(),
                            bytes: BinaryPayload::inline(controller_state),
                        },
                        heron_dsp_runtime::protocol::PluginStateChunk {
                            key: "ara-document".to_owned(),
                            bytes: BinaryPayload::inline(ara_document_state),
                        },
                    ],
                },
            },
            Err(error) => plugin_error(instance_id, PluginFailureStage::StateSave, &error),
        }
    }

    fn editor_result(
        &self,
        instance_id: &str,
        preference: PluginEditorPreference,
    ) -> ControlResult {
        if !self.instances.contains_key(instance_id) {
            return missing_instance(instance_id, PluginFailureStage::Editor);
        }
        if !preference.is_valid() {
            return invalid_argument(
                instance_id,
                PluginFailureStage::Editor,
                "VST3 editor zoom is outside 50...400",
            );
        }
        ControlResult::PluginEditor {
            active_mode: preference.mode,
            open: false,
        }
    }
}

fn inline_bytes(payload: BinaryPayload) -> Result<Vec<u8>, &'static str> {
    match payload {
        BinaryPayload::Inline { bytes } => Ok(bytes),
        BinaryPayload::Shared { .. } | BinaryPayload::Attachment { .. } => {
            Err("external VST3 state was not materialized")
        }
    }
}

fn merge_dual_mono_host_requests(
    primary: Vec<Vst3HostRequest>,
    secondary: Vec<Vst3HostRequest>,
) -> Vec<Vst3HostRequest> {
    let primary_len = primary.len();
    let mut merged = primary;
    for request in secondary {
        if !merged[..primary_len].contains(&request) {
            merged.push(request);
        }
    }
    merged
}

fn push_pending_host_request(
    pending: &mut VecDeque<(String, Vst3HostRequest)>,
    instance_id: String,
    request: Vst3HostRequest,
) {
    if request == Vst3HostRequest::DirtyChanged(true)
        && pending.iter().any(|(pending_id, pending_request)| {
            pending_id == &instance_id && pending_request == &request
        })
    {
        return;
    }
    if pending.len() == HOST_REQUEST_CAPACITY {
        pending.pop_front();
    }
    pending.push_back((instance_id, request));
}

fn is_audio_benchmark_instance(instance_id: &str) -> bool {
    instance_id.starts_with("__heron-audio-benchmark-")
}

#[cfg(test)]
#[allow(clippy::wildcard_imports)]
mod tests;
