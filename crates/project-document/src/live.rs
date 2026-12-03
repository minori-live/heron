//! Independent Live documents. Runtime activation is acknowledged by the audio
//! host before its generation is admitted for volatile edits or capture.
mod activation;
mod file;
mod perform;
mod repository;
mod rig;
mod types;

use crate::working::WorkingCopy;
use crate::{DocumentError, OpenMode, Result};
use std::path::Path;

pub use activation::{LiveActivation, ResolvedPlugin};
pub use perform::{CapturePreview, CaptureSelection, LivePerformance};
pub use rig::{
    ChannelKind, LiveChannel, LiveSend, MidiBinding, MidiInput, MidiMessage, MidiRoute, MidiSwitch,
    RelativeEncoding, RigConfiguration, RigEdit, SendTap,
};
pub use types::{ChannelField, Field, FieldValue, LiveEdit, LiveLayer, ResolvedField};

pub struct LiveDocument {
    file: file::LiveFile,
    working: WorkingCopy,
    active_generation: Option<u64>,
    last_generation: u64,
    identity: std::sync::Arc<()>,
}

impl LiveDocument {
    pub fn create(path: &Path, recovery: &Path) -> Result<Self> {
        let (file, working) = file::LiveFile::create(path, recovery)?;
        Ok(Self {
            file,
            working,
            active_generation: None,
            last_generation: 0,
            identity: std::sync::Arc::new(()),
        })
    }

    pub fn open(path: &Path, recovery: &Path, mode: OpenMode) -> Result<Self> {
        let (file, working) = file::LiveFile::open(path, recovery, mode)?;
        Ok(Self {
            file,
            working,
            active_generation: None,
            last_generation: 0,
            identity: std::sync::Arc::new(()),
        })
    }

    pub fn revision(&self) -> Result<i64> {
        repository::revision(&self.working.db().read_transaction()?)
    }
    pub fn available_history(&self) -> Result<(bool, bool)> {
        let tx = self.working.db().read_transaction()?;
        let rows = crate::catalog::query(
            tx.connection(),
            "SELECT EXISTS(SELECT 1 FROM live_history WHERE undone=0),EXISTS(SELECT 1 FROM live_history WHERE undone=1)",
            [],
        )?;
        let row = rows.first().ok_or(DocumentError::InvalidDocument)?;
        Ok((row[0].as_int() == Some(1), row[1].as_int() == Some(1)))
    }
    pub fn has_edits(&self) -> bool {
        self.working.has_edits()
    }

    pub fn override_counts(&self) -> Result<std::collections::BTreeMap<String, u64>> {
        let tx = self.working.db().read_transaction()?;
        let rows = crate::catalog::query(
            tx.connection(),
            "SELECT layer,count(*) FROM live_field GROUP BY layer",
            [],
        )?;
        rows.iter()
            .map(|r| {
                let id = r[0]
                    .to_text()
                    .ok_or(DocumentError::InvalidDocument)?
                    .to_owned();
                let count = r[1].as_int().ok_or(DocumentError::InvalidDocument)?;
                Ok((
                    id,
                    u64::try_from(count).map_err(|_| DocumentError::InvalidDocument)?,
                ))
            })
            .collect()
    }
    pub fn layers(&self) -> Result<Vec<LiveLayer>> {
        repository::layers(&self.working.db().read_transaction()?)
    }

    pub fn configuration(&self) -> Result<RigConfiguration> {
        rig::configuration(&self.working.db().read_transaction()?)
    }
    pub fn channels(&self) -> Result<Vec<LiveChannel>> {
        rig::channels(&self.working.db().read_transaction()?)
    }
    pub fn sends(&self) -> Result<Vec<LiveSend>> {
        rig::sends(&self.working.db().read_transaction()?)
    }
    pub fn bindings(&self) -> Result<Vec<MidiBinding>> {
        rig::bindings(&self.working.db().read_transaction()?)
    }

    pub fn resolve(&self, layer: &str, field: &Field) -> Result<Option<ResolvedField>> {
        repository::resolve(&self.working.db().read_transaction()?, layer, field)
    }

    pub fn edit(&mut self, expected: i64, operation: &str, edits: &[LiveEdit]) -> Result<i64> {
        if self.active_generation.is_some() {
            return Err(DocumentError::InvalidCommand);
        }
        self.apply(expected, operation, edits)
    }

    fn apply(&mut self, expected: i64, operation: &str, edits: &[LiveEdit]) -> Result<i64> {
        self.working.edit(
            |db| repository::revision(&db.read_transaction()?),
            |db| repository::edit(db, expected, operation, edits),
        )
    }

    pub fn undo(&mut self, expected: i64, operation: &str) -> Result<i64> {
        self.history(expected, operation, false)
    }

    pub fn redo(&mut self, expected: i64, operation: &str) -> Result<i64> {
        self.history(expected, operation, true)
    }

    fn history(&mut self, expected: i64, operation: &str, redo: bool) -> Result<i64> {
        if self.active_generation.is_some() {
            return Err(DocumentError::InvalidCommand);
        }
        self.working.edit(
            |db| repository::revision(&db.read_transaction()?),
            |db| repository::history(db, expected, operation, redo),
        )
    }

    pub fn save(&mut self) -> Result<()> {
        self.file.save(&mut self.working)
    }

    /// Publish persisted edits to a fresh path. The original document and
    /// any volatile performance overlay keep their current state.
    pub fn save_copy(&mut self, path: &Path) -> Result<()> {
        file::LiveFile::save_copy(&mut self.working, path)
    }

    pub fn discard(self) -> Result<()> {
        self.working.discard()
    }
}
