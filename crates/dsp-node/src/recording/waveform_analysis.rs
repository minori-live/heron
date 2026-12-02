use super::*;
use super::{finalize::finalize, writer_format::recording_error};
use heron_audio_host::engine::{media::MediaFile, waveform::analyze};
use heron_dsp_runtime::protocol::MediaFileRange;

/// The Electron bridge represents offsets as exact JS integers. Native callers
/// can use the full u64 range through MediaFile.
#[napi(object)]
pub struct NativeWaveformMediaRange {
    pub asset_id: String,
    pub offset: i64,
    pub length: i64,
}

impl NativeWaveformMediaRange {
    fn decode(&self) -> Result<MediaFileRange> {
        let positive = |n| {
            u64::try_from(n).map_err(|_| Error::new(Status::InvalidArg, "negative media range"))
        };
        Ok(MediaFileRange {
            asset_id: self.asset_id.clone(),
            offset: positive(self.offset)?,
            length: positive(self.length)?,
        })
    }
}

pub(crate) fn analyze_waveform_path(path: &str) -> Result<NativeAnalyzedWaveform> {
    analyze_source(path, None)
}

fn analyze_source(path: &str, range: Option<&MediaFileRange>) -> Result<NativeAnalyzedWaveform> {
    let media = MediaFile::open(path, range)
        .map_err(|error| recording_error("could not open waveform source", error))?;
    let waveform =
        analyze(&media).map_err(|error| recording_error("could not analyze waveform", error))?;
    let channels = waveform.channels;
    let levels = waveform
        .levels
        .into_iter()
        .map(|level| {
            let count = level.peaks.len() / (usize::from(channels) * 2);
            let bucket_count = u32::try_from(count)
                .map_err(|_| Error::new(Status::InvalidArg, "waveform has too many buckets"))?;
            let peaks = level
                .peaks
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>()
                .into();
            Ok(NativeWaveformLevel {
                frames_per_bucket: level.frames_per_bucket,
                bucket_count,
                peaks,
            })
        })
        .collect::<Result<_>>()?;
    Ok(NativeAnalyzedWaveform {
        sample_rate: waveform.sample_rate,
        channels: u32::from(channels),
        frame_count: i64::try_from(waveform.frames)
            .map_err(|_| Error::new(Status::InvalidArg, "waveform has too many frames"))?,
        waveform_levels: levels,
    })
}

pub struct AnalyzeWaveformTask {
    path: String,
    range: Option<NativeWaveformMediaRange>,
}

#[napi]
impl Task for AnalyzeWaveformTask {
    type Output = NativeAnalyzedWaveform;
    type JsValue = NativeAnalyzedWaveform;

    fn compute(&mut self) -> Result<Self::Output> {
        let range = self
            .range
            .as_ref()
            .map(NativeWaveformMediaRange::decode)
            .transpose()?;
        analyze_source(&self.path, range.as_ref())
    }

    fn resolve(&mut self, _env: napi::Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output)
    }
}

#[napi]
pub fn analyze_waveform(
    path: String,
    range: Option<NativeWaveformMediaRange>,
) -> napi::bindgen_prelude::AsyncTask<AnalyzeWaveformTask> {
    napi::bindgen_prelude::AsyncTask::new(AnalyzeWaveformTask { path, range })
}

pub struct FinalizeRecordingTask {
    config: NativeFinalizeRecordingConfig,
}

impl FinalizeRecordingTask {
    pub fn new(config: NativeFinalizeRecordingConfig) -> Self {
        Self { config }
    }
}

#[napi]
impl Task for FinalizeRecordingTask {
    type Output = NativeFinalizedRecording;
    type JsValue = NativeFinalizedRecording;

    fn compute(&mut self) -> Result<Self::Output> {
        finalize(&self.config)
    }

    fn resolve(&mut self, _env: napi::Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output)
    }
}

#[napi]
pub fn finalize_recording(
    config: NativeFinalizeRecordingConfig,
) -> napi::bindgen_prelude::AsyncTask<FinalizeRecordingTask> {
    napi::bindgen_prelude::AsyncTask::new(FinalizeRecordingTask::new(config))
}
