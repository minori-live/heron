//! Private recording journals survive reopening a saved document and discarding
//! its working database. Only a successful saved revision can retire a take.
use crate::{DocumentError, Result, StudioDocument, catalog};
use heron_project_storage::ProjectStorage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

mod group;
mod precision;
pub use group::CaptureSlice;
pub use precision::{RecordingPrecision, TpdfDither};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Take {
    pub id: String,
    pub channel: String,
    pub start_frame: i64,
    pub sample_rate: u32,
    pub channels: u16,
    #[serde(default)]
    pub precision: RecordingPrecision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureSlice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingTake {
    pub take: Take,
    pub path: PathBuf,
    pub capture_path: PathBuf,
    pub placed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeIssue {
    pub id: String,
    pub directory: PathBuf,
}

pub fn take_id(operation: &str) -> String {
    hex::encode(Sha256::digest(operation))
}

impl PendingTake {
    pub fn recording_config(
        &self,
        time_reference: i64,
    ) -> Result<heron_dsp_runtime::protocol::RecordingStartConfig> {
        let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
        Ok(heron_dsp_runtime::protocol::RecordingStartConfig {
            path: self
                .capture_path
                .to_str()
                .ok_or(DocumentError::InvalidCommand)?
                .to_owned(),
            asset_id: self.take.id[..32].to_owned(),
            originator: "Heron".into(),
            origination_date: now.format("%Y-%m-%d").to_string(),
            origination_time: now.format("%H:%M:%S").to_string(),
            time_reference,
            sample_rate: self.take.sample_rate,
            channels: self
                .take
                .capture
                .as_ref()
                .map_or(self.take.channels, |c| c.total)
                .into(),
        })
    }
}

pub(super) fn directory(db: &ProjectStorage, path: &Path, root: &Path) -> Result<PathBuf> {
    let tx = db.read_transaction()?;
    let rows = catalog::query(
        tx.connection(),
        "SELECT document_id FROM studio WHERE singleton=1",
        [],
    )?;
    let identity = rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.to_blob())
        .filter(|v| v.len() == 16)
        .ok_or(DocumentError::InvalidDocument)?;
    let mut key = Sha256::new();
    key.update(identity);
    key.update(path.as_os_str().as_encoded_bytes());
    Ok(root.join("recordings").join(hex::encode(key.finalize())))
}

pub(crate) fn journal_path(root: &Path, id: &str) -> Result<PathBuf> {
    if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(DocumentError::InvalidCommand);
    }
    Ok(root.join(id))
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) fn write_reservation(root: &Path, id: &str, take: &impl Serialize) -> Result<()> {
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new()
        .prefix(".pending-")
        .tempdir_in(root)?;
    let mut header = File::create_new(stage.path().join("take.msgpack"))?;
    header.write_all(&rmp_serde::to_vec_named(take).map_err(io::Error::other)?)?;
    header.sync_all()?;
    drop(header);
    sync_dir(stage.path())?;
    fs::rename(stage.path(), journal_path(root, id)?)?;
    sync_dir(root)?;
    Ok(())
}

pub(crate) fn retire(root: &Path, id: &str) -> Result<()> {
    let directory = journal_path(root, id)?;
    if directory.try_exists()? {
        let retired = tempfile::Builder::new()
            .prefix(".retired-")
            .tempdir_in(root)?;
        fs::rename(&directory, retired.path().join("take"))?;
        sync_dir(root)?;
        retired.close()?;
    }
    Ok(())
}

impl StudioDocument {
    pub fn reserve_take(
        &self,
        channel: &str,
        start_frame: i64,
        sample_rate: u32,
        channels: u16,
        operation: &str,
    ) -> Result<PendingTake> {
        self.reserve_take_precision(
            channel,
            start_frame,
            sample_rate,
            channels,
            RecordingPrecision::Float32,
            operation,
        )
    }
    pub(super) fn reserve_take_precision(
        &self,
        channel: &str,
        start_frame: i64,
        sample_rate: u32,
        channels: u16,
        precision: RecordingPrecision,
        operation: &str,
    ) -> Result<PendingTake> {
        if operation.is_empty()
            || start_frame < 0
            || sample_rate == 0
            || !(1..=2).contains(&channels)
            || !self
                .channels()?
                .iter()
                .any(|c| c.id == channel && c.kind == "audio")
        {
            return Err(DocumentError::InvalidCommand);
        }
        let id = take_id(operation);
        let take = Take {
            id: id.clone(),
            channel: channel.into(),
            start_frame,
            sample_rate,
            channels,
            capture: None,
            precision,
        };
        fs::create_dir_all(&self.takes_path)?;
        let dir = journal_path(&self.takes_path, &id)?;
        if dir.try_exists()? {
            let journal = self.read_take(&id)?;
            if journal.take != take {
                return Err(DocumentError::OperationMismatch);
            }
            return Ok(journal);
        }
        write_reservation(&self.takes_path, &id, &take)?;
        self.read_take(&id)
    }

    fn read_take(&self, id: &str) -> Result<PendingTake> {
        let dir = journal_path(&self.takes_path, id)?;
        let take: Take = rmp_serde::from_slice(&fs::read(dir.join("take.msgpack"))?)
            .map_err(|_| DocumentError::InvalidDocument)?;
        if take.id != id
            || !(1..=2).contains(&take.channels)
            || take.sample_rate == 0
            || take.start_frame < 0
        {
            return Err(DocumentError::InvalidDocument);
        }
        let placed = self
            .operation_revision(&format!("take-place-{id}"))?
            .is_some();
        let capture_path = match &take.capture {
            Some(slice) => slice.path(&self.takes_path, take.channels)?,
            None => dir.join("audio.bwf"),
        };
        Ok(PendingTake {
            take,
            capture_path,
            path: dir.join("audio.bwf"),
            placed,
        })
    }

    pub fn pending_takes(&self) -> Result<Vec<PendingTake>> {
        Ok(self.take_inventory()?.0)
    }

    pub fn take_inventory(&self) -> Result<(Vec<PendingTake>, Vec<TakeIssue>)> {
        if !self.takes_path.try_exists()? {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut pending = Vec::new();
        let mut issues = Vec::new();
        for entry in fs::read_dir(&self.takes_path)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str() else { continue };
            if journal_path(&self.takes_path, id).is_ok() && entry.file_type()?.is_dir() {
                match self.read_take(id) {
                    Ok(take) => pending.push(take),
                    Err(DocumentError::InvalidDocument | DocumentError::Io(_)) => {
                        issues.push(TakeIssue {
                            id: id.into(),
                            directory: entry.path(),
                        })
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        pending.sort_by(|a, b| a.take.id.cmp(&b.take.id));
        issues.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((pending, issues))
    }

    /// Finalize the captured bytes first. A later failure placing the region
    /// keeps its asset and its journal, so the operation can be resumed.
    pub fn finish_take(&mut self, id: &str, repair: bool) -> Result<()> {
        let journal = self.read_take(id)?;
        if journal.placed {
            return Ok(());
        }
        if journal.take.capture.is_some() && !journal.path.try_exists()? {
            group::separate(std::slice::from_ref(&journal), repair)?;
        }
        let mut original = File::open(&journal.path)?;
        let mut repaired;
        let file = if repair && journal.take.capture.is_none() {
            // Recover a copy. Keep the only capture byte-for-byte until saved.
            repaired = tempfile::NamedTempFile::new_in(&self.takes_path)?;
            io::copy(&mut original, repaired.as_file_mut())?;
            crate::recording_header::repair_recording_header(
                repaired.path(),
                journal.take.channels.into(),
            )?;
            repaired.as_file_mut()
        } else {
            &mut original
        };
        file.rewind()?;
        let fmt = bwavfile::WaveReader::new(&mut *file)
            .and_then(|mut r| r.format())
            .map_err(|_| DocumentError::InvalidCommand)?;
        if fmt.sample_rate != journal.take.sample_rate || fmt.channel_count != journal.take.channels
        {
            return Err(DocumentError::InvalidCommand);
        }
        let mut encoded = journal
            .take
            .precision
            .encode(file, &journal.take, &self.takes_path)?;
        let file = encoded
            .as_mut()
            .map(|temp| temp.as_file_mut())
            .unwrap_or(file);
        file.rewind()?;
        let mut hash = Sha256::new();
        let mut chunk = vec![0; 64 * 1024];
        loop {
            let n = file.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            hash.update(&chunk[..n]);
        }
        let source: [u8; 32] = hash.finalize().into();
        let asset_id = hex::encode(source);
        let import_id = format!("take-import-{id}");
        if self.operation_revision(&import_id)?.is_none() {
            file.rewind()?;
            self.import_canonical(
                source,
                &format!("Take {}", &id[..8]),
                file,
                self.revision()?,
                &import_id,
            )?;
        }
        self.place_audio(
            &asset_id,
            &journal.take.channel,
            journal.take.start_frame,
            self.revision()?,
            &format!("take-place-{id}"),
        )?;
        Ok(())
    }

    pub fn discard_take(&self, id: &str) -> Result<()> {
        let group = self.read_take(id).ok().and_then(|take| take.take.capture);
        retire(&self.takes_path, id)?;
        if let Some(group) = group {
            group.retire_if_unused(&self.takes_path)?;
        }
        Ok(())
    }

    pub(super) fn clean_saved_takes(&self) -> Result<()> {
        for take in self.midi_take_inventory()?.0 {
            if take.placed {
                self.discard_midi_take(&take.id)?;
            }
        }
        for journal in self.pending_takes()? {
            if journal.placed {
                self.discard_take(&journal.take.id)?;
            }
        }
        Ok(())
    }
}
