use std::path::Path;

use heron_project_document::{
    DocumentError,
    audio_import::{ImportMetadata, prepare_audio},
};
use napi::{Error, Result, Status, Task};
use napi_derive::napi;

use crate::recording::{NativeWaveformLevel, analyze_waveform_path};

#[napi(object)]
pub struct NativeAudioImportConfig {
    pub input_path: String,
    pub output_path: String,
    pub asset_id: String,
    pub originator: String,
    pub origination_date: String,
    pub origination_time: String,
}

#[napi(object)]
pub struct NativeImportedAudio {
    pub path: String,
    pub content_hash: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub bit_depth: String,
    pub frame_count: i64,
    pub time_reference: i64,
    pub waveform_levels: Vec<NativeWaveformLevel>,
}

fn transcode(config: &NativeAudioImportConfig) -> Result<NativeImportedAudio> {
    let destination = Path::new(&config.output_path);
    let directory = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let prepared = prepare_audio(
        Path::new(&config.input_path),
        directory,
        Some(ImportMetadata {
            asset_id: &config.asset_id,
            originator: &config.originator,
            origination_date: &config.origination_date,
            origination_time: &config.origination_time,
        }),
    )
    .map_err(|error| {
        let status = match error {
            DocumentError::InvalidAudio(_) => Status::InvalidArg,
            _ => Status::GenericFailure,
        };
        Error::new(status, error.to_string())
    })?;
    let content_hash = prepared.hash_hex();
    let analyzed = analyze_waveform_path(&prepared.file.path().to_string_lossy())?;
    prepared
        .file
        .persist(destination)
        .map_err(|error| Error::from(error.error))?;
    Ok(NativeImportedAudio {
        path: config.output_path.clone(),
        content_hash,
        sample_rate: analyzed.sample_rate,
        channels: analyzed.channels,
        bit_depth: "float32".to_owned(),
        frame_count: analyzed.frame_count,
        time_reference: 0,
        waveform_levels: analyzed.waveform_levels,
    })
}

pub struct ImportAudioFileTask {
    config: NativeAudioImportConfig,
}

#[napi]
impl Task for ImportAudioFileTask {
    type Output = NativeImportedAudio;
    type JsValue = NativeImportedAudio;

    fn compute(&mut self) -> Result<Self::Output> {
        transcode(&self.config)
    }

    fn resolve(&mut self, _env: napi::Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output)
    }
}

#[napi]
pub fn import_audio_file(
    config: NativeAudioImportConfig,
) -> napi::bindgen_prelude::AsyncTask<ImportAudioFileTask> {
    napi::bindgen_prelude::AsyncTask::new(ImportAudioFileTask { config })
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write, fs, path::PathBuf, time::SystemTime};

    use bwavfile::WaveWriter;
    use heron_project_document::audio_import::float_format;
    use sha2::Digest;

    use super::*;

    fn temporary_file(label: &str, extension: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("time moves forward")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "heron-audio-import-{label}-{}-{nonce}.{extension}",
            std::process::id()
        ))
    }

    fn write_input(path: &Path, channels: usize) {
        let writer = WaveWriter::create(path, float_format(48_000, channels))
            .expect("create import fixture");
        let mut audio = writer.audio_frame_writer().expect("open fixture audio");
        let samples = (0..128 * channels)
            .map(|index| (index as f32 / 128.0).sin() * 0.25)
            .collect::<Vec<_>>();
        audio.write_frames(&samples).expect("write fixture frames");
        audio.end().expect("finalize fixture");
    }

    #[test]
    fn transcode_canonicalizes_audio_and_reports_source_identity() {
        let input = temporary_file("source", "wav");
        let output = temporary_file("canonical", "bwf");
        write_input(&input, 2);
        let mut expected_hash = String::new();
        for byte in sha2::Sha256::digest(fs::read(&input).expect("read fixture")) {
            write!(expected_hash, "{byte:02x}").unwrap();
        }

        let imported = transcode(&NativeAudioImportConfig {
            input_path: input.to_string_lossy().into_owned(),
            output_path: output.to_string_lossy().into_owned(),
            asset_id: "asset-1".to_owned(),
            originator: "Heron test".to_owned(),
            origination_date: "2026-08-08".to_owned(),
            origination_time: "12:00:00".to_owned(),
        })
        .expect("transcode audio");

        assert_eq!(imported.path, output.to_string_lossy());
        assert_eq!(imported.content_hash, expected_hash);
        assert_eq!(imported.sample_rate, 48_000);
        assert_eq!(imported.channels, 2);
        assert_eq!(imported.bit_depth, "float32");
        assert_eq!(imported.frame_count, 128);
        assert!(!imported.waveform_levels.is_empty());
        assert!(output.exists());

        fs::remove_file(input).expect("remove input fixture");
        fs::remove_file(output).expect("remove canonical fixture");
    }

    #[test]
    fn decode_audio_rejects_invalid_media_instead_of_importing_empty_audio() {
        let input = temporary_file("invalid", "mp3");
        fs::write(&input, b"not an audio stream").expect("write invalid fixture");

        let output = temporary_file("unmodified", "wav");
        fs::write(&output, b"previous output").expect("write existing output");
        let error = transcode(&NativeAudioImportConfig {
            input_path: input.to_string_lossy().into_owned(),
            output_path: output.to_string_lossy().into_owned(),
            asset_id: "asset".to_owned(),
            originator: "Heron".to_owned(),
            origination_date: "2026-08-08".to_owned(),
            origination_time: "12:00:00".to_owned(),
        })
        .err()
        .expect("reject invalid audio");
        assert_eq!(error.status, Status::InvalidArg);
        assert_eq!(
            fs::read(&output).expect("read existing output"),
            b"previous output"
        );
        fs::remove_file(output).expect("remove output");

        assert!(
            error
                .to_string()
                .contains("unsupported or invalid audio file")
        );
        fs::remove_file(input).expect("remove invalid fixture");
    }
}
