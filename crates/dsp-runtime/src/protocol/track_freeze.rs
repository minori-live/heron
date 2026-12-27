use serde::{Deserialize, Serialize};

use super::{BounceJobState, LiveMixerGraph};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrackFreezeMode {
    PreFader,
    SourceOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFreezeRenderRequest {
    pub operation_id: String,
    pub graph_revision: u64,
    pub graph: LiveMixerGraph,
    pub channel_id: String,
    pub mode: TrackFreezeMode,
    pub start_frame: u64,
    pub end_frame: u64,
    pub output_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrackFreezeJobPhase {
    Preparing,
    Rendering,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFreezeJobStatus {
    pub operation_id: String,
    pub state: BounceJobState,
    pub phase: TrackFreezeJobPhase,
    pub completed_units: u64,
    pub total_units: u64,
    pub rendered_frames: Option<u64>,
    pub tail_frames: Option<u64>,
    pub latency_samples: Option<u32>,
    pub tail_truncated: bool,
    pub error: Option<String>,
}
