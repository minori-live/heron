use serde::{Deserialize, Serialize};

use super::{
    ApplicationCaptureSnapshot, ApplicationCaptureTargetDescriptor, AudioBackend,
    AudioBenchmarkReport, AudioDeviceList, AudioDeviceRecovery, AudioRuntime, BinaryPayload,
    BounceJobStatus, CompiledAudioGraphSnapshot, GraphTransactionValue, MidiInputSnapshot,
    MidiRecordingResult, MixerChannelMeter, PluginEditorMode, PluginEditorToolbarState,
    PluginParameter, PluginStateEnvelope, RecordingResult, RecordingWaveform,
    RoundTripLatencyMeasurement, RpcError, RpcResult, TrackFreezeJobStatus, TransportState,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriorityResponse {
    pub request_id: u64,
    pub result: PriorityResult,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum PriorityResult {
    Heartbeat {
        tokio_generation: u64,
        winit_generation: u64,
        callback_generation: u64,
        transport_state: String,
    },
    Accepted,
    Busy,
    Error {
        error: RpcError,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlResponse {
    pub request_id: u64,
    pub result: ControlResult,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ControlResult {
    PluginAnalysis {
        plugin_analysis_status: super::PluginAnalysisJobStatus,
    },
    Pong,
    BenchmarkEcho {
        payload: BinaryPayload,
    },
    AudioBenchmark {
        report: AudioBenchmarkReport,
    },
    Heartbeat {
        callback_generation: u64,
        transport_state: String,
    },
    Accepted,
    AudioBackends {
        backends: Vec<AudioBackend>,
    },
    AudioDevices {
        devices: AudioDeviceList,
    },
    ApplicationCaptureTargets {
        targets: Vec<ApplicationCaptureTargetDescriptor>,
    },
    ApplicationCaptures {
        captures: Vec<ApplicationCaptureSnapshot>,
    },
    AudioRuntime {
        runtime: AudioRuntime,
    },
    AudioDeviceRecovery {
        recovery: Option<AudioDeviceRecovery>,
        runtime: Option<AudioRuntime>,
    },
    RoundTripLatencyMeasurement {
        measurement: RoundTripLatencyMeasurement,
    },
    MixerSnapshot {
        meters: Vec<MixerChannelMeter>,
    },
    CompiledGraphSnapshot {
        snapshot: Option<CompiledAudioGraphSnapshot>,
    },
    TransportSnapshot {
        transport: TransportState,
    },
    MidiInputSnapshot {
        midi_input: MidiInputSnapshot,
    },
    RecordingStopped {
        recording: RecordingResult,
    },
    MidiRecordingStopped {
        #[serde(rename = "midi_recording")]
        recording: MidiRecordingResult,
    },
    RecordingWaveform {
        waveform: RecordingWaveform,
    },
    BounceOutput {
        status: BounceJobStatus,
    },
    TrackFreeze {
        status: TrackFreezeJobStatus,
    },
    PluginLoaded {
        runtime_handle: u32,
        latency_samples: u32,
        tail_samples: Option<u32>,
    },
    PluginParameters {
        parameters: Vec<PluginParameter>,
    },
    PluginState {
        state: PluginStateEnvelope,
    },
    GraphTransaction {
        result: Box<RpcResult<GraphTransactionValue>>,
    },
    Busy,
    PluginEditor {
        active_mode: PluginEditorMode,
        open: bool,
    },
    PluginEditorToolbar {
        state: PluginEditorToolbarState,
    },
    Error {
        error: RpcError,
    },
}
