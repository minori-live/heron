use super::{PendingTake, Take, journal_path, retire, take_id, write_reservation};
use crate::{DocumentError, Result, StudioDocument, audio_import::float_format};
use bwavfile::{AudioFrameWriter, WaveReader, WaveWriter};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureSlice {
    pub group: String,
    /// Zero-based offset in the engine's packed recording frame.
    pub first: u16,
    pub total: u16,
}

impl CaptureSlice {
    pub(super) fn path(&self, root: &Path, width: u16) -> Result<PathBuf> {
        if self.total > 32
            || self
                .first
                .checked_add(width)
                .is_none_or(|end| end > self.total)
        {
            return Err(DocumentError::InvalidDocument);
        }
        Ok(journal_path(&root.join(".captures"), &self.group)?.join("interleaved.bwf"))
    }
    pub(super) fn retire_if_unused(&self, root: &Path) -> Result<()> {
        let groups = root.join(".captures");
        let file = journal_path(&groups, &self.group)?.join("take.msgpack");
        let ids: Vec<String> =
            rmp_serde::from_slice(&fs::read(file)?).map_err(|_| DocumentError::InvalidDocument)?;
        for id in ids {
            if journal_path(root, &id)?.try_exists()? {
                return Ok(());
            }
        }
        retire(&groups, &self.group)
    }
}

impl StudioDocument {
    pub fn reserve_audio_group(
        &self,
        tracks: &[(String, u16)],
        start: i64,
        rate: u32,
        operation: &str,
    ) -> Result<Vec<PendingTake>> {
        self.reserve_audio_group_with_precision(
            tracks,
            start,
            rate,
            super::RecordingPrecision::Float32,
            operation,
        )
    }
    pub fn reserve_audio_group_with_precision(
        &self,
        tracks: &[(String, u16)],
        start: i64,
        rate: u32,
        precision: super::RecordingPrecision,
        operation: &str,
    ) -> Result<Vec<PendingTake>> {
        if let [(channel, width)] = tracks {
            return self
                .reserve_take_precision(channel, start, rate, *width, precision, operation)
                .map(|take| vec![take]);
        }
        let channels = self.channels()?;
        let mut seen = HashSet::new();
        let mut total = 0u16;
        for (channel, width) in tracks {
            if !(1..=2).contains(width)
                || !seen.insert(channel)
                || !channels
                    .iter()
                    .any(|c| c.kind == "audio" && c.id == *channel)
            {
                return Err(DocumentError::InvalidCommand);
            }
            total = total
                .checked_add(*width)
                .ok_or(DocumentError::InvalidCommand)?;
        }
        if !(1..=32).contains(&total) || start < 0 || rate == 0 || operation.is_empty() {
            return Err(DocumentError::InvalidCommand);
        }
        let group = take_id(operation);
        let ids: Vec<_> = tracks
            .iter()
            .map(|(channel, _)| take_id(&format!("{operation}\0{channel}")))
            .collect();
        let groups = self.takes_path.join(".captures");
        let folder = journal_path(&groups, &group)?;
        if folder.try_exists()? {
            let existing: Vec<String> =
                rmp_serde::from_slice(&fs::read(folder.join("take.msgpack"))?)
                    .map_err(|_| DocumentError::InvalidDocument)?;
            if existing != ids {
                return Err(DocumentError::OperationMismatch);
            }
        } else {
            write_reservation(&groups, &group, &ids)?;
        }
        let mut first = 0;
        let mut results = Vec::new();
        for ((channel, width), id) in tracks.iter().zip(ids) {
            let take = Take {
                id: id.clone(),
                channel: channel.clone(),
                start_frame: start,
                sample_rate: rate,
                channels: *width,
                precision,
                capture: Some(CaptureSlice {
                    group: group.clone(),
                    first,
                    total,
                }),
            };
            first += width;
            if !journal_path(&self.takes_path, &id)?.try_exists()? {
                write_reservation(&self.takes_path, &id, &take)?;
            }
            let reserved = self.read_take(&id)?;
            if reserved.take != take {
                return Err(DocumentError::OperationMismatch);
            }
            results.push(reserved);
        }
        Ok(results)
    }

    pub fn finish_audio_group(&mut self, ids: &[String]) -> Result<()> {
        let mut missing = Vec::new();
        for id in ids {
            let take = self.read_take(id)?;
            if take.take.capture.is_some() && !take.placed && !take.path.try_exists()? {
                missing.push(take);
            }
        }
        if !missing.is_empty() {
            separate(&missing, false)?;
        }
        for id in ids {
            self.finish_take(id, false)?;
        }
        Ok(())
    }
}

struct Output<'a> {
    journal: &'a PendingTake,
    start: usize,
    width: usize,
    temp: tempfile::NamedTempFile,
    sink: AudioFrameWriter<File>,
    block: Vec<f32>,
}

/// The engine writes one interleaved float BWF. Split it in one bounded pass.
/// Each completed per-track BWF is atomically published and can recover alone.
pub(super) fn separate(takes: &[PendingTake], repair: bool) -> Result<()> {
    let first = &takes[0];
    let capture = first
        .take
        .capture
        .as_ref()
        .ok_or(DocumentError::InvalidCommand)?;
    let width = usize::from(capture.total);
    let mut source = File::open(&first.capture_path)?;
    let repaired;
    if repair {
        repaired = tempfile::NamedTempFile::new_in(
            first.path.parent().ok_or(DocumentError::InvalidDocument)?,
        )?;
        io::copy(&mut source, &mut repaired.reopen()?)?;
        crate::recording_header::repair_recording_header(
            repaired.path(),
            u32::from(capture.total),
        )?;
        source = repaired.reopen()?;
    }
    let mut wave = WaveReader::new(BufReader::new(source)).map_err(io::Error::other)?;
    let fmt = wave.format().map_err(io::Error::other)?;
    if fmt.channel_count != capture.total
        || fmt.sample_rate != first.take.sample_rate
        || fmt.common_format() != bwavfile::CommonFormat::IeeeFloatPCM
        || fmt.bits_per_sample != 32
    {
        return Err(DocumentError::InvalidDocument);
    }
    let metadata = wave
        .broadcast_extension()
        .map_err(io::Error::other)?
        .ok_or(DocumentError::InvalidDocument)?;
    let mut frames = wave.frame_length().map_err(io::Error::other)?;
    if frames == 0 {
        return Err(DocumentError::InvalidCommand);
    }
    let mut source = wave.audio_frame_reader().map_err(io::Error::other)?;
    let mut outputs = Vec::new();
    const BLOCK: usize = 4096;
    for journal in takes {
        if journal.capture_path != first.capture_path || journal.take.sample_rate != fmt.sample_rate
        {
            return Err(DocumentError::InvalidDocument);
        }
        let selection = journal
            .take
            .capture
            .as_ref()
            .ok_or(DocumentError::InvalidDocument)?;
        if selection.total != capture.total {
            return Err(DocumentError::InvalidDocument);
        }
        let width = usize::from(journal.take.channels);
        let temp = tempfile::NamedTempFile::new_in(
            journal
                .path
                .parent()
                .ok_or(DocumentError::InvalidDocument)?,
        )?;
        let mut writer = WaveWriter::new(temp.reopen()?, float_format(fmt.sample_rate, width))
            .map_err(io::Error::other)?;
        let bext = crate::audio_import::broadcast_metadata(
            &journal.take.id[..32],
            &metadata.originator,
            &metadata.origination_date,
            &metadata.origination_time,
            metadata.time_reference,
            format!(
                "A=PCM,F={},W=32,M={width} channel,T=Heron recording\r\n",
                fmt.sample_rate
            ),
        );
        writer
            .write_broadcast_metadata(&bext)
            .map_err(io::Error::other)?;
        outputs.push(Output {
            journal,
            start: usize::from(selection.first),
            width,
            temp,
            sink: writer.audio_frame_writer().map_err(io::Error::other)?,
            block: Vec::with_capacity(BLOCK * width),
        });
    }
    let mut interleaved = vec![0f32; BLOCK * width];
    while frames > 0 {
        let count = frames.min(BLOCK as u64) as usize;
        let block = &mut interleaved[..count * width];
        if source.read_frames(block).map_err(io::Error::other)? != count as u64 {
            return Err(DocumentError::InvalidDocument);
        }
        for out in &mut outputs {
            out.block.clear();
            for frame in block.chunks_exact(width) {
                out.block
                    .extend_from_slice(&frame[out.start..out.start + out.width]);
            }
            out.sink
                .write_frames(&out.block)
                .map_err(io::Error::other)?;
        }
        frames -= count as u64;
    }
    for out in outputs {
        out.sink.end().map_err(io::Error::other)?;
        out.temp.as_file().sync_all()?;
        out.temp
            .persist_noclobber(&out.journal.path)
            .map_err(|e| e.error)?;
    }
    Ok(())
}
