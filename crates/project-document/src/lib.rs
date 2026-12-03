//! Studio document commands shared by native desktop front ends.
pub mod audio_import;
mod catalog;
mod configuration;
pub use configuration::{PROJECT_SAMPLE_RATES, StudioConfiguration};
pub mod freeze;
mod inputs;
pub use inputs::{MidiTrackInput, TrackInput};
pub mod live;
pub mod midi;
mod mixer;
mod mixer_lanes;
mod mixer_routes;
pub use mixer_lanes::{bus_lane, route_consumers};
mod mixer_settings;
pub use mixer_routes::{RouteFormats, RouteOwner};
pub use mixer_settings::{MixerSettings, StripSetting};
pub mod plugin_audio;
pub mod recording_header;
mod regions;
mod sends;
pub mod studio_plugins;
pub mod takes;
mod track_order;
mod working;
mod workspace;

use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use heron_project_container::{ContainerError, ProjectWriter, SavedProject};
use heron_project_storage::{ProjectStorage, StorageError};
use thiserror::Error;

pub use catalog::{Asset, Channel};
pub use regions::{AudioClip, AudioPlacement};
pub use sends::{SendSettings, StudioSend};
use working::WorkingCopy;

#[derive(Debug, Error)]
pub enum DocumentError {
    #[error(transparent)]
    Container(#[from] ContainerError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Database(#[from] turso_core::LimboError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("invalid project document")]
    InvalidDocument,
    #[error("document kind does not match the requested format")]
    WrongKind,
    #[error(
        "This project uses the earlier PostgreSQL archive format. Open it in the Electron version of Heron."
    )]
    LegacyArchive,
    #[error("unsupported document version {0}")]
    UnsupportedVersion(i64),
    #[error("recoverable working copy exists")]
    RecoveryAvailable,
    #[error("working copy belongs to another saved generation")]
    RecoveryMismatch,
    #[error("unexpected document revision")]
    Conflict,
    #[error("operation id was already used for a different edit")]
    OperationMismatch,
    #[error("invalid document command")]
    InvalidCommand,
    #[error("Clear dependent Live overrides in {0} before removing this item")]
    LiveOverrides(String),
    #[error("Import cancelled")]
    ImportCancelled,
    #[error("{0}")]
    InvalidAudio(String),
    #[error("audio object cannot be played as a contiguous extent")]
    FragmentedMedia,
}

type Result<T> = std::result::Result<T, DocumentError>;

impl DocumentError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Conflict => "revision-conflict",
            Self::OperationMismatch => "operation-mismatch",
            Self::InvalidCommand => "invalid-command",
            Self::LiveOverrides(_) => "live-dependent-overrides",
            Self::ImportCancelled => "cancelled",
            Self::InvalidAudio(_) => "invalid-audio",
            Self::RecoveryAvailable => "recovery-available",
            Self::RecoveryMismatch => "recovery-mismatch",
            Self::FragmentedMedia => "fragmented-media",
            Self::WrongKind => "document-format-mismatch",
            Self::LegacyArchive => "legacy-project-archive",
            Self::UnsupportedVersion(_) => "unsupported-document-version",
            Self::InvalidDocument | Self::Container(ContainerError::InvalidRoot) => {
                "invalid-document"
            }
            Self::Container(ContainerError::Busy) => "document-busy",
            Self::Container(ContainerError::UnsupportedVersion(_)) => {
                "unsupported-document-version"
            }
            Self::Io(err) if err.kind() == io::ErrorKind::AlreadyExists => "already-exists",
            Self::Storage(_) | Self::Database(_) | Self::Io(_) | Self::Container(_) => {
                "reconcile-required"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenMode {
    Ask,
    Recover,
    Saved,
}

pub struct StudioDocument {
    working: WorkingCopy,
    writer: ProjectWriter,
    path: PathBuf,
    takes_path: PathBuf,
    legacy_midi_names: midi::LegacyNames,
}

impl StudioDocument {
    pub fn create(path: &Path, recovery_root: &Path) -> Result<Self> {
        check_extension(path)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staged = tempfile::tempdir_in(parent)?;
        let mut db = ProjectStorage::open_working(&staged.path().join("seed.db"))?;
        catalog::initialize(&mut db)?;
        let mut image = tempfile::tempfile_in(staged.path())?;
        db.snapshot_to(&mut image)?;
        image.rewind()?;
        let staged_path = staged.path().join("new.hrs");
        let mut writer = ProjectWriter::create_new(&staged_path)?;
        writer.publish(0, image)?;
        drop(writer);
        tempfile::TempPath::try_from_path(staged_path)?
            .persist_noclobber(path)
            .map_err(|error| error.error)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Self::open(path, recovery_root, OpenMode::Ask)
    }

    pub fn open(path: &Path, recovery_root: &Path, mode: OpenMode) -> Result<Self> {
        check_extension(path)?;
        let path = path.canonicalize()?;
        let writer = match ProjectWriter::open(&path) {
            Err(ContainerError::InvalidRoot) if is_legacy_archive(&mut File::open(&path)?)? => {
                return Err(DocumentError::LegacyArchive);
            }
            result => result?,
        };
        let mut saved = SavedProject::open(&path)?;
        let mut working = WorkingCopy::open(&path, recovery_root, &mut saved, mode)?;
        working.set_media_source(File::open(&path)?);
        let takes_path = takes::directory(working.db(), &path, recovery_root)?;
        let doc = Self {
            working,
            writer,
            path,
            takes_path,
            legacy_midi_names: Default::default(),
        };
        catalog::validate(doc.working.db())?;
        if !doc.is_dirty() {
            doc.clean_saved_takes()?;
        }
        Ok(doc)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_dirty(&self) -> bool {
        self.working.has_edits()
    }

    pub fn revision(&self) -> Result<i64> {
        catalog::revision(self.working.db())
    }

    pub fn history_availability(&self) -> Result<(bool, bool)> {
        let tx = self.working.db().read_transaction()?;
        let rows = catalog::query(
            tx.connection(),
            "SELECT EXISTS(SELECT 1 FROM edit_history WHERE undone=0), EXISTS(SELECT 1 FROM edit_history WHERE undone=1)",
            [],
        )?;
        let row = rows.first().ok_or(DocumentError::InvalidDocument)?;
        Ok((row[0].as_int() == Some(1), row[1].as_int() == Some(1)))
    }

    pub fn operation_revision(&self, id: &str) -> Result<Option<i64>> {
        catalog::receipt(self.working.db(), id)
    }

    pub fn channels(&self) -> Result<Vec<Channel>> {
        catalog::channels(self.working.db())
    }

    pub fn assets(&self) -> Result<Vec<Asset>> {
        catalog::assets(self.working.db())
    }

    pub fn set_gain(
        &mut self,
        id: &str,
        db: f64,
        expected: i64,
        operation_id: &str,
    ) -> Result<i64> {
        self.working.edit(catalog::revision, |store| {
            catalog::set_gain(store, id, db, expected, operation_id)
        })
    }

    pub fn undo(&mut self, expected: i64, operation_id: &str) -> Result<i64> {
        self.working.edit(catalog::revision, |store| {
            catalog::history(store, false, expected, operation_id)
        })
    }

    pub fn redo(&mut self, expected: i64, operation_id: &str) -> Result<i64> {
        self.working.edit(catalog::revision, |store| {
            catalog::history(store, true, expected, operation_id)
        })
    }

    /// The importer supplies the hash of the encoded source and canonical BWF bytes.
    /// Placement is a separate document edit. Reimporting reuses the first asset.
    pub fn import_canonical(
        &mut self,
        source_hash: [u8; 32],
        name: &str,
        bytes: impl Read + Seek,
        expected: i64,
        operation_id: &str,
    ) -> Result<Asset> {
        self.working.edit(catalog::revision, |store| {
            catalog::import(
                store,
                &mut self.writer,
                bytes,
                catalog::ImportRequest {
                    freeze: None,
                    source: source_hash,
                    name,
                    expected,
                    op: operation_id,
                    control: &Default::default(),
                },
            )
        })
    }

    pub fn place_audio(
        &mut self,
        asset_id: &str,
        channel_id: &str,
        start_frame: i64,
        expected: i64,
        operation_id: &str,
    ) -> Result<i64> {
        self.working.edit(catalog::revision, |store| {
            catalog::place(
                store,
                asset_id,
                channel_id,
                start_frame,
                expected,
                operation_id,
            )
        })
    }

    pub fn save(&mut self) -> Result<u64> {
        if !self.working.has_edits() {
            self.clean_saved_takes()?;
            return Ok(self.writer.generation());
        }
        let mut snapshot = self.working.checkpoint()?;
        snapshot.rewind()?;
        let generation = self.writer.publish(self.writer.generation(), snapshot)?;
        // If bookkeeping fails the newly published root is authoritative.
        self.working
            .saved(SavedProject::open(&self.path)?.snapshot_digest())?;
        self.clean_saved_takes()?;
        Ok(generation)
    }

    /// Save the current working revision to a fresh destination. The open
    /// document and its recovery decision remain independent of this copy.
    pub fn save_copy(&mut self, destination: &Path) -> Result<()> {
        check_extension(destination)?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staged = tempfile::tempdir_in(parent)?;
        let path = staged.path().join("copy.hrs");
        let mut source = File::open(&self.path)?;
        let mut snapshot = self.working.checkpoint()?;
        snapshot.rewind()?;
        let db_path = staged.path().join("copy.db");
        io::copy(&mut snapshot, &mut File::create_new(&db_path)?)?;
        let mut catalog = ProjectStorage::open_working(&db_path)?;
        let mut writer = ProjectWriter::create_new(&path)?;
        let mut relocated =
            std::collections::HashMap::<(u64, u64), heron_project_container::Extent>::new();
        catalog.relocate_media(|offset, len| {
            if let Some(extent) = relocated.get(&(offset, len)) {
                return Ok(extent.offset);
            }
            source.seek(io::SeekFrom::Start(offset))?;
            let extent = writer
                .append_media((&mut source).take(len))
                .map_err(io::Error::other)?;
            if extent.length != len {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            relocated.insert((offset, len), extent);
            Ok(extent.offset)
        })?;
        // Check all retained sources, including assets that undo can restore.
        // The source document and all of its readers retain their original offsets.
        let mut expected = catalog::retained_audio_extents(self.working.db())?;
        expected.extend(self.midi_extents()?);
        for original in &mut expected {
            let moved = relocated
                .get(&(original.offset, original.length))
                .ok_or(DocumentError::InvalidDocument)?;
            if moved.digest != original.digest {
                return Err(ContainerError::Checksum.into());
            }
            *original = *moved;
        }
        let mut rebased = tempfile::tempfile_in(staged.path())?;
        catalog.snapshot_to(&mut rebased)?;
        rebased.rewind()?;
        writer.publish(0, rebased)?;
        drop(writer);
        let mut saved = SavedProject::open(&path)?;
        for extent in expected {
            saved.copy_asset(extent, io::sink())?;
        }
        drop(saved);
        tempfile::TempPath::try_from_path(path)?
            .persist_noclobber(destination)
            .map_err(|error| error.error)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }

    /// Ordinary drop preserves dirty data; an explicit discard retires it.
    pub fn discard(self) -> Result<()> {
        self.working.discard()
    }
}

fn is_legacy_archive(file: &mut File) -> Result<bool> {
    // Electron's project save is an uncompressed PostgreSQL data-directory tar.
    use std::io::SeekFrom;
    file.seek(SeekFrom::Start(257))?;
    let mut magic = [0u8; 5];
    let result = file.read_exact(&mut magic);
    file.rewind()?;
    match result {
        Ok(()) => Ok(&magic == b"ustar"),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn check_extension(path: &Path) -> Result<()> {
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("hrs") || ext.eq_ignore_ascii_case("heron"))
    {
        Ok(())
    } else {
        Err(DocumentError::WrongKind)
    }
}
