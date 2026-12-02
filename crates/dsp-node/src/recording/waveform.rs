use super::*;

#[napi(object)]
pub struct NativeWaveformLevel {
    pub frames_per_bucket: u32,
    pub bucket_count: u32,
    pub peaks: Buffer,
}

#[napi(object)]
pub struct NativeAnalyzedWaveform {
    pub sample_rate: u32,
    pub channels: u32,
    pub frame_count: i64,
    pub waveform_levels: Vec<NativeWaveformLevel>,
}

#[napi(object)]
pub struct NativeRecordingStartConfig {
    pub path: String,
    pub asset_id: String,
    pub originator: String,
    pub origination_date: String,
    pub origination_time: String,
    pub time_reference: i64,
}

#[napi(object)]
pub struct NativeRecordingResult {
    pub path: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub frame_count: i64,
    pub dropout_frames: i64,
}

#[napi(object)]
pub struct NativeFinalizeRecordingConfig {
    pub input_path: String,
    pub output_path: String,
    pub target_sample_rate: u32,
    pub bit_depth: String,
    pub asset_id: String,
    pub originator: String,
    pub origination_date: String,
    pub origination_time: String,
    pub time_reference: i64,
    pub channel_indices: Option<Vec<u32>>,
}

#[napi(object)]
pub struct NativeFinalizedRecording {
    pub path: String,
    pub content_hash: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub bit_depth: String,
    pub frame_count: i64,
    pub time_reference: i64,
    pub waveform_levels: Vec<NativeWaveformLevel>,
}
