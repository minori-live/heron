use serde::{Deserialize, Serialize};

use super::{ApplicationCaptureLogicalTarget, LiveMidiClip, LivePluginInstance, ResourceRef};
use crate::tempo::{TempoEvent, TimeSignatureEvent};

const fn default_project_end_tick() -> u64 {
    61_440
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LiveMixerSystemRole {
    Metronome,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveMixerChannel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: String,
    pub kind: String,
    pub system_role: Option<LiveMixerSystemRole>,
    pub gain_db: f64,
    pub pan: f64,
    pub muted: bool,
    pub soloed: bool,
    pub output_channel_id: Option<String>,
    pub output_bus: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_format: Option<crate::protocol::CompiledGraphSignalWidth>,
    pub record_armed: bool,
    #[serde(default)]
    pub input_monitoring: bool,
    #[serde(default)]
    pub midi_input_port_id: Option<String>,
    #[serde(default)]
    pub midi_input_port_name: Option<String>,
    #[serde(default)]
    pub midi_input_channel: Option<u8>,
    pub input_source: Option<String>,
    pub input_channels: Vec<u32>,
    #[serde(default)]
    pub application_capture: Option<ApplicationCaptureLogicalTarget>,
    pub hardware_output_channels: Vec<u32>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LiveMixerSendTap {
    Pre,
    Post,
    PostPan,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveMixerSend {
    pub id: String,
    pub source_channel_id: String,
    pub target_channel_id: Option<String>,
    pub target_bus: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_format: Option<crate::protocol::CompiledGraphSignalWidth>,
    pub enabled: bool,
    pub tap: LiveMixerSendTap,
    pub level_db: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFileRange {
    pub asset_id: String,
    pub offset: u64,
    pub length: u64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveMixerClip {
    pub id: String,
    pub channel_id: String,
    pub start_frame: i64,
    pub source_offset_frames: i64,
    pub length_frames: i64,
    pub fade_in_frames: i64,
    pub fade_out_frames: i64,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_range: Option<MediaFileRange>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum LiveLatencyPolicy {
    #[default]
    Normal,
    LowLatency {
        target_output_channel_id: String,
        plugin_budget_samples: u32,
    },
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveMixerGraph {
    pub sample_rate: u32,
    #[serde(default = "default_project_end_tick")]
    pub project_end_tick: u64,
    #[serde(default)]
    pub latency_policy: LiveLatencyPolicy,
    pub channels: Vec<LiveMixerChannel>,
    pub sends: Vec<LiveMixerSend>,
    pub clips: Vec<LiveMixerClip>,
    pub plugins: Vec<LivePluginInstance>,
    pub midi_clips: Vec<LiveMidiClip>,
    pub tempo_events: Vec<TempoEvent>,
    pub time_signature_events: Vec<TimeSignatureEvent>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareGraphRequest {
    pub helper_epoch: String,
    pub project_graph: ResourceRef,
    pub base_revision: u64,
    pub graph_revision: u64,
    pub graph: LiveMixerGraph,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphTransactionRequest {
    pub helper_epoch: String,
    pub project_graph: ResourceRef,
    pub base_revision: u64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GraphDeploymentStatus {
    Empty,
    Prepared,
    Active,
    Degraded,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphCandidateSnapshot {
    pub operation_id: String,
    pub project_graph: ResourceRef,
    pub base_revision: u64,
    pub graph_revision: u64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GraphOperationOutcome {
    Committed,
    NotCommitted,
    Quarantined,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphOperationSnapshot {
    pub operation_id: String,
    pub outcome: GraphOperationOutcome,
    pub graph_revision: u64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphDeploymentSnapshot {
    pub helper_epoch: String,
    pub engine: ResourceRef,
    pub status: GraphDeploymentStatus,
    pub committed_project_graph: Option<ResourceRef>,
    pub committed_revision: u64,
    pub observed_revision: u64,
    pub candidate: Option<GraphCandidateSnapshot>,
    pub last_operation: Option<GraphOperationSnapshot>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum GraphTransactionValue {
    Prepared {
        snapshot: GraphDeploymentSnapshot,
    },
    Activated {
        snapshot: GraphDeploymentSnapshot,
    },
    Aborted {
        operation_id: String,
        existed: bool,
        snapshot: GraphDeploymentSnapshot,
    },
    Snapshot {
        snapshot: GraphDeploymentSnapshot,
    },
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixerParameterPreview {
    pub target: String,
    pub id: String,
    pub parameter: String,
    pub value: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixerChannelMeter {
    pub channel_id: String,
    pub pre_left: f64,
    pub pre_right: f64,
    pub post_left: f64,
    pub post_right: f64,
    pub held_left: f64,
    pub held_right: f64,
    pub clipped: bool,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompiledGraphSignalWidth {
    Mono,
    Stereo,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompiledGraphPluginState {
    Active,
    Bypassed,
    Unavailable,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompiledGraphNodeKind {
    HardwareInput,
    ApplicationInput,
    BusInput,
    TimelineInput,
    InstrumentInput,
    Channel,
    Effect,
    Send,
    Master,
    HardwareOutput,
    WidthAdapter,
    PdcDelay,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompiledGraphEdgeKind {
    Signal,
    MainRoute,
    SendRoute,
    SidechainRoute,
    HardwareRoute,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledGraphNode {
    pub id: String,
    pub kind: CompiledGraphNodeKind,
    pub label: String,
    pub channel_id: Option<String>,
    pub plugin_instance_id: Option<String>,
    pub signal_width: CompiledGraphSignalWidth,
    pub latency_samples: u32,
    pub plugin_state: Option<CompiledGraphPluginState>,
    #[serde(default)]
    pub latency_sensitive: bool,
    #[serde(default)]
    pub low_latency_bypassed: bool,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledGraphEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub kind: CompiledGraphEdgeKind,
    pub signal_width: CompiledGraphSignalWidth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_input_port_key: Option<String>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledAudioGraphSnapshot {
    pub graph_revision: u64,
    pub build_generation: u64,
    pub sample_rate: u32,
    #[serde(default)]
    pub low_latency_unavoidable_latency_samples: u32,
    #[serde(default)]
    pub has_low_latency_monitoring_path: bool,
    pub nodes: Vec<CompiledGraphNode>,
    pub edges: Vec<CompiledGraphEdge>,
}
