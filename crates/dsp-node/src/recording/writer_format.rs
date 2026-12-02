use super::*;
pub(super) use heron_project_document::audio_import::{broadcast_metadata, float_format};

pub(crate) fn recording_error(context: &str, error: impl std::fmt::Display) -> Error {
    Error::new(Status::GenericFailure, format!("{context}: {error}"))
}

pub(super) fn float_stereo_format(sample_rate: u32) -> WaveFmt {
    float_format(sample_rate, 2)
}

pub(super) fn pcm_stereo_format(sample_rate: u32, bits_per_sample: u16) -> WaveFmt {
    WaveFmt::new_pcm_stereo(sample_rate, bits_per_sample)
}
