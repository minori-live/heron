//! Bounded import of encoded audio to seekable float32 Broadcast Wave media.
use std::fmt::Display;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::SystemTime;

use bwavfile::{
    AudioFrameWriter, Bext, CommonFormat, WAVE_TAG_FLOAT, WaveFmt, WaveReader, WaveWriter,
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use symphonia::core::{
    audio::AudioSpec,
    codecs::audio::AudioDecoderOptions,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};
use symphonia::default::{get_codecs, get_probe};

use crate::{Asset, DocumentError, Result, StudioDocument};

pub struct ImportMetadata<'a> {
    pub asset_id: &'a str,
    pub originator: &'a str,
    pub origination_date: &'a str,
    pub origination_time: &'a str,
}

pub struct PreparedAudio {
    pub file: tempfile::NamedTempFile,
    pub source_hash: [u8; 32],
}

/// Shared by the document worker and the import dialog. Cancellation and the
/// metadata commit compete for one transition out of the running state.
#[derive(Debug, Default)]
pub struct ImportControl(AtomicU8);

impl ImportControl {
    const RUNNING: u8 = 0;
    const CANCELLED: u8 = 1;
    const COMMITTING: u8 = 2;

    pub fn cancel(&self) -> bool {
        self.0
            .compare_exchange(
                Self::RUNNING,
                Self::CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }
    pub(super) fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Acquire) == Self::CANCELLED {
            Err(DocumentError::ImportCancelled)
        } else {
            Ok(())
        }
    }
    pub(super) fn commit(&self) -> Result<()> {
        self.0
            .compare_exchange(
                Self::RUNNING,
                Self::COMMITTING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map(|_| ())
            .map_err(|_| DocumentError::ImportCancelled)
    }
    pub(super) fn reader<R: Read>(&self, source: R) -> impl Read {
        struct Cancellable<'a, R>(&'a ImportControl, R);
        impl<R: Read> Read for Cancellable<'_, R> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.check().map_err(io::Error::other)?;
                self.1.read(buf)
            }
        }
        Cancellable(self, source)
    }
}

impl PreparedAudio {
    pub fn hash_hex(&self) -> String {
        hex::encode(self.source_hash)
    }
}

impl StudioDocument {
    pub fn import_audio(
        &mut self,
        path: &Path,
        expected: i64,
        operation_id: &str,
    ) -> Result<Asset> {
        self.import_audio_with_control(path, expected, operation_id, &ImportControl::default())
    }

    pub fn import_audio_with_control(
        &mut self,
        path: &Path,
        expected: i64,
        operation_id: &str,
        control: &ImportControl,
    ) -> Result<Asset> {
        self.import_media(path, expected, operation_id, control, None)
    }

    pub(super) fn import_media(
        &mut self,
        path: &Path,
        expected: i64,
        operation_id: &str,
        control: &ImportControl,
        freeze: Option<&crate::freeze::FreezeSource>,
    ) -> Result<Asset> {
        let name = path
            .file_name()
            .ok_or(DocumentError::InvalidCommand)?
            .to_string_lossy();
        let directory = self.path.parent().ok_or(DocumentError::InvalidDocument)?;
        let (snapshot, source_hash) = spool(path, directory, control)?;
        let mut file = if crate::catalog::has_asset(self.working.db(), source_hash)? {
            // Duplicate lookup only needs the source identity.
            snapshot
        } else {
            transcode_spool(snapshot, source_hash, path, directory, None, control)?
                .file
                .into_file()
        };
        self.working.edit(crate::catalog::revision, |db| {
            crate::catalog::import(
                db,
                &mut self.writer,
                &mut file,
                crate::catalog::ImportRequest {
                    freeze,
                    source: source_hash,
                    name: &name,
                    expected,
                    op: operation_id,
                    control,
                },
            )
        })
    }
}

fn invalid_audio(error: impl Display) -> DocumentError {
    DocumentError::InvalidAudio(format!("unsupported or invalid audio file: {error}"))
}

// Decode exactly the bytes that defined the deduplication key, even if the
// source is replaced or edited during an import.
fn spool(source: &Path, directory: &Path, control: &ImportControl) -> Result<(File, [u8; 32])> {
    let mut input = File::open(source)?;
    let mut snapshot = tempfile::tempfile_in(directory)?;
    let mut hasher = Sha256::new();
    let mut block = vec![0; 1024 * 1024];
    loop {
        control.check()?;
        let read = input.read(&mut block)?;
        if read == 0 {
            break;
        }
        snapshot.write_all(&block[..read])?;
        hasher.update(&block[..read]);
    }
    snapshot.rewind()?;
    Ok((snapshot, hasher.finalize().into()))
}

pub fn prepare_audio(
    source: &Path,
    directory: &Path,
    metadata: Option<ImportMetadata<'_>>,
) -> Result<PreparedAudio> {
    let control = ImportControl::default();
    let (snapshot, source_hash) = spool(source, directory, &control)?;
    transcode_spool(snapshot, source_hash, source, directory, metadata, &control)
}

fn transcode_spool(
    mut snapshot: File,
    source_hash: [u8; 32],
    source: &Path,
    directory: &Path,
    metadata: Option<ImportMetadata<'_>>,
    control: &ImportControl,
) -> Result<PreparedAudio> {
    let asset_id = hex::encode(source_hash);
    let now = DateTime::<Utc>::from(SystemTime::now());
    let date = now.format("%Y-%m-%d").to_string();
    let time = now.format("%H:%M:%S").to_string();
    let metadata = metadata.unwrap_or(ImportMetadata {
        asset_id: &asset_id[..32],
        originator: "Heron",
        origination_date: &date,
        origination_time: &time,
    });
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    let mut magic = [0; 4];
    snapshot.read_exact(&mut magic).map_err(invalid_audio)?;
    snapshot.rewind()?;
    let mut writer: Option<AudioFrameWriter<File>> = None;
    let mut pending = Vec::<f32>::with_capacity(256 * 1024);
    let mut emit = |rate, channels, samples: &[f32]| -> Result<()> {
        control.check()?;
        if samples.is_empty() {
            return Ok(());
        }
        if rate == 0 || !(1..=2).contains(&channels) {
            return Err(invalid_audio(
                "only mono and stereo audio with a sample rate are supported",
            ));
        }
        let audio = match &mut writer {
            Some(audio) => audio,
            None => {
                let mut wave = WaveWriter::new(file.reopen()?, float_format(rate, channels))
                    .map_err(io::Error::other)?;
                let bext = broadcast_metadata(
                    metadata.asset_id,
                    metadata.originator,
                    metadata.origination_date,
                    metadata.origination_time,
                    0,
                    format!("A=PCM,F={rate},W=32,M={channels} channel,T=Heron media import\r\n"),
                );
                wave.write_broadcast_metadata(&bext)
                    .map_err(io::Error::other)?;
                writer.insert(wave.audio_frame_writer().map_err(io::Error::other)?)
            }
        };
        pending.extend_from_slice(samples);
        if pending.len() >= 256 * 1024 {
            audio.write_frames(&pending).map_err(io::Error::other)?;
            pending.clear();
        }
        Ok(())
    };
    match &magic {
        b"RF64" | b"BW64" => decode_rf64(snapshot, &mut emit)?,
        _ => decode_packets(snapshot, source, &mut emit)?,
    }
    let mut writer = writer.ok_or_else(|| invalid_audio("no decodable samples"))?;
    if !pending.is_empty() {
        writer.write_frames(&pending).map_err(io::Error::other)?;
    }
    writer.end().map_err(io::Error::other)?;
    file.as_file().sync_all()?;
    file.as_file_mut().rewind()?;
    Ok(PreparedAudio { file, source_hash })
}

fn decode_packets(
    source: File,
    path: &Path,
    emit: &mut impl FnMut(u32, usize, &[f32]) -> Result<()>,
) -> Result<()> {
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    let mut format = get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(invalid_audio)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| invalid_audio("no default audio track"))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| invalid_audio("missing audio codec"))?;
    let mut decoder = get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(invalid_audio)?;
    let mut expected_spec: Option<AudioSpec> = None;
    let mut samples = Vec::<f32>::new();
    while let Some(packet) = format.next_packet().map_err(invalid_audio)? {
        if packet.track_id != track_id {
            continue;
        }
        let decoded = decoder.decode(&packet).map_err(invalid_audio)?;
        let spec = decoded.spec();
        if expected_spec
            .as_ref()
            .is_some_and(|expected| expected != spec)
        {
            return Err(invalid_audio(
                "sample rate or channel layout changes during import",
            ));
        }
        expected_spec.get_or_insert_with(|| spec.clone());
        decoded.copy_to_vec_interleaved(&mut samples);
        emit(spec.rate(), spec.channels().count(), &samples)?;
    }
    Ok(())
}

fn decode_rf64(
    source: File,
    emit: &mut impl FnMut(u32, usize, &[f32]) -> Result<()>,
) -> Result<()> {
    let mut reader = WaveReader::new(BufReader::new(source)).map_err(invalid_audio)?;
    let format = reader.format().map_err(invalid_audio)?;
    let channels = usize::from(format.channel_count);
    if !(1..=2).contains(&channels)
        || !matches!(
            (format.common_format(), format.bits_per_sample),
            (CommonFormat::IntegerPCM, 8 | 16 | 24 | 32) | (CommonFormat::IeeeFloatPCM, 32)
        )
        || format.block_alignment != format.channel_count * (format.bits_per_sample / 8)
    {
        return Err(invalid_audio("unsupported RF64 format"));
    }
    let mut audio = reader.audio_frame_reader().map_err(invalid_audio)?;
    let mut samples = vec![0.0_f32; 4096 * channels];
    loop {
        let frames = audio.read_frames(&mut samples).map_err(invalid_audio)?;
        if frames == 0 {
            return Ok(());
        }
        emit(
            format.sample_rate,
            channels,
            &samples[..frames as usize * channels],
        )?;
    }
}

pub fn float_format(sample_rate: u32, channels: usize) -> WaveFmt {
    let channels = channels.clamp(1, u16::MAX as usize) as u16;
    let block_alignment = channels.saturating_mul(4);
    WaveFmt {
        tag: WAVE_TAG_FLOAT,
        channel_count: channels,
        sample_rate,
        bytes_per_second: sample_rate.saturating_mul(u32::from(block_alignment)),
        block_alignment,
        bits_per_sample: 32,
        extended_format: None,
    }
}

pub fn broadcast_metadata(
    asset_id: &str,
    originator: &str,
    origination_date: &str,
    origination_time: &str,
    time_reference: u64,
    coding_history: String,
) -> Bext {
    Bext {
        description: format!("Heron recording {asset_id}"),
        originator: originator.to_owned(),
        originator_reference: asset_id.to_owned(),
        origination_date: origination_date.to_owned(),
        origination_time: origination_time.to_owned(),
        time_reference,
        version: 1,
        umid: None,
        loudness_value: None,
        loudness_range: None,
        max_true_peak_level: None,
        max_momentary_loudness: None,
        max_short_term_loudness: None,
        coding_history,
    }
}
