use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioEngineConfig {
    pub backend: String,
    pub input_device_id: String,
    pub output_device_id: String,
    pub buffer_size: u32,
    pub session_sample_rate: Option<u32>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioBackend {
    pub id: String,
    pub label: String,
    pub available: bool,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub default_sample_rate: Option<u32>,
    pub min_buffer_size: Option<u32>,
    pub max_buffer_size: Option<u32>,
    pub channel_count: Option<u32>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceList {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioStreamDirection {
    Input,
    Output,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioDeviceFaultKind {
    DeviceNotAvailable,
    StreamInvalidated,
    HostUnavailable,
    DeviceBusy,
    BackendError,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioDeviceRecoveryPhase {
    WaitingForAuthorization,
    WaitingForChange,
    AttemptingOriginal,
    OriginalRestored,
    ApplyingSelection,
    SelectionFailed,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceRecovery {
    pub recovery_id: u64,
    pub revision: u64,
    pub candidate_revision: u64,
    pub attempt_generation: u64,
    pub phase: AudioDeviceRecoveryPhase,
    pub original_config: AudioEngineConfig,
    pub candidates: AudioDeviceList,
    pub lost_directions: Vec<AudioStreamDirection>,
    pub fault: AudioDeviceFaultKind,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioRuntime {
    pub state: String,
    pub requested_buffer_size: Option<u32>,
    pub sample_rate: Option<u32>,
    pub input_sample_rate: Option<u32>,
    pub output_sample_rate: Option<u32>,
    pub input_buffer_size: Option<u32>,
    pub output_buffer_size: Option<u32>,
    pub ring_buffer_capacity_frames: Option<u32>,
    pub ring_buffer_fill_frames: Option<u32>,
    pub input_latency_ms: Option<f64>,
    pub output_latency_ms: Option<f64>,
    pub ring_buffer_latency_ms: Option<f64>,
    pub engine_latency_ms: Option<f64>,
    pub estimated_round_trip_latency_ms: Option<f64>,
    pub xruns: u32,
    pub clock_sync: String,
    pub buffer_fallback: bool,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationCaptureLogicalTarget {
    pub platform: String,
    #[serde(default)]
    pub bundle_identifier: Option<String>,
    pub executable_path: String,
    pub executable_name: String,
    pub include_process_tree: bool,
}

impl ApplicationCaptureLogicalTarget {
    /// Resolves a saved application on this platform across restarts and PID changes.
    pub fn matches_application(&self, candidate: &Self) -> bool {
        if self.platform != candidate.platform {
            return false;
        }
        if self.platform == "macos"
            && let (Some(requested), Some(current)) =
                (&self.bundle_identifier, &candidate.bundle_identifier)
            && !requested.is_empty()
        {
            return requested.eq_ignore_ascii_case(current);
        }
        self.executable_path
            .eq_ignore_ascii_case(&candidate.executable_path)
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationCaptureTargetDescriptor {
    pub runtime_id: String,
    pub process_id: u32,
    pub display_name: String,
    pub executable_path: String,
    pub logical_target: ApplicationCaptureLogicalTarget,
    pub channel_count: u32,
    pub status: String,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationCaptureSnapshot {
    pub runtime_id: String,
    pub process_id: Option<u32>,
    pub display_name: String,
    pub executable_path: String,
    pub logical_target: ApplicationCaptureLogicalTarget,
    pub channel_count: u32,
    pub status: String,
    pub dropout_frames: u64,
    pub overflow_frames: u64,
    pub underflow_frames: u64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundTripLatencyMeasurementRequest {
    pub input_channel: u32,
    pub output_channel: u32,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundTripLatencyMeasurement {
    pub status: String,
    pub input_channel: Option<u32>,
    pub output_channel: Option<u32>,
    pub measured_round_trip_latency_ms: Option<f64>,
    pub failure: Option<String>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioBenchmarkScenario {
    pub id: String,
    pub label: String,
    pub description: String,
    pub sample_rate: u32,
    pub block_size: u32,
    pub tracks: u32,
    pub buses: u32,
    pub sends: u32,
    pub plugins: u32,
    pub elapsed_ms: f64,
    pub audio_duration_ms: f64,
    pub average_block_ms: f64,
    pub p95_block_ms: f64,
    pub p99_block_ms: f64,
    pub max_block_ms: f64,
    pub buffer_budget_ms: f64,
    pub p99_deadline_utilization_percent: f64,
    pub deadline_misses: u32,
    pub measured_blocks: u32,
    pub realtime_factor: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioBenchmarkReport {
    pub duration_ms: f64,
    pub overall_realtime_factor: f64,
    pub worst_p99_deadline_utilization_percent: f64,
    pub scenarios: Vec<AudioBenchmarkScenario>,
}
