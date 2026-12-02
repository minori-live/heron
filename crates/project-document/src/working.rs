use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use heron_project_container::SavedProject;
use heron_project_storage::ProjectStorage;
use sha2::{Digest, Sha256};

use crate::{DocumentError, OpenMode, Result};

/// Access is serialized by the exclusively opened project writer.
pub(super) struct WorkingCopy {
    db: Option<ProjectStorage>,
    directory: PathBuf,
    base: [u8; 32],
    dirty: bool,
    needs_reopen: bool,
}

impl WorkingCopy {
    pub fn open(
        path: &Path,
        root: &Path,
        saved: &mut SavedProject,
        mode: OpenMode,
    ) -> Result<Self> {
        let mut working = Self::open_snapshot(
            path,
            root,
            "studio",
            saved.snapshot_digest(),
            mode,
            |target| {
                saved.copy_snapshot(target)?;
                Ok(())
            },
            crate::catalog::validate,
        )?;
        let db = working.db.as_mut().expect("newly opened working database");
        let schema = db.schema_transaction()?;
        schema
            .connection()
            .execute(include_str!("arrangement.sql"))?;
        schema.commit()?;
        Ok(working)
    }

    pub(super) fn open_snapshot(
        path: &Path,
        root: &Path,
        kind: &str,
        base: [u8; 32],
        mode: OpenMode,
        copy: impl FnOnce(&mut File) -> Result<()>,
        validate: impl FnOnce(&ProjectStorage) -> Result<()>,
    ) -> Result<Self> {
        fs::create_dir_all(root)?;
        let key = Sha256::digest(path.as_os_str().as_encoded_bytes());
        let directory = root.join(format!("{kind}-{}", hex::encode(key)));
        let marker = directory.join("unsaved");
        let db_path = directory.join("working.db");
        let pending = match fs::read(&marker) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        if let Some(bytes) = pending {
            if mode == OpenMode::Ask {
                return Err(DocumentError::RecoveryAvailable);
            }
            if mode == OpenMode::Recover {
                if bytes.as_slice() != base || !db_path.is_file() {
                    return Err(DocumentError::RecoveryMismatch);
                }
                let db = ProjectStorage::open_working(&db_path)?;
                validate(&db)?;
                return Ok(Self {
                    db: Some(db),
                    directory,
                    base,
                    dirty: true,
                    needs_reopen: false,
                });
            }
        }
        let staged = tempfile::tempdir_in(root)?;
        let mut seed = File::create_new(staged.path().join("working.db"))?;
        copy(&mut seed)?;
        seed.sync_all()?;
        drop(seed);
        // Validate the candidate before retiring recoverable work, including
        // a same-extension file from a different lineage or a newer version.
        validate(&ProjectStorage::open_working(
            &staged.path().join("working.db"),
        )?)?;
        if directory.try_exists()? {
            retire(&directory)?;
        }
        sync_dir(staged.path())?;
        fs::rename(staged.path(), &directory)?;
        sync_dir(root)?;
        let db = ProjectStorage::open_working(&db_path)?;
        Ok(Self {
            db: Some(db),
            directory,
            base,
            dirty: false,
            needs_reopen: false,
        })
    }

    pub fn db(&self) -> &ProjectStorage {
        self.db
            .as_ref()
            .expect("working database closed only during drop or discard")
    }

    pub fn set_media_source(&mut self, file: File) {
        self.db
            .as_mut()
            .expect("open working database")
            .set_media_source(file);
    }

    pub fn begin_edit(&mut self) -> Result<()> {
        if self.needs_reopen {
            return Err(DocumentError::RecoveryMismatch);
        }
        if !self.dirty {
            let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
            file.write_all(&self.base)?;
            file.as_file().sync_all()?;
            file.persist_noclobber(self.directory.join("unsaved"))
                .map_err(|err| err.error)?;
            self.dirty = true;
            sync_dir(&self.directory)?;
        }
        Ok(())
    }

    pub fn has_edits(&self) -> bool {
        self.dirty
    }

    /// The marker must precede the transaction for crash recovery. A rejected
    /// edit or an idempotent replay can remove it after observing the same revision.
    pub fn edit<T>(
        &mut self,
        revision: impl Fn(&ProjectStorage) -> Result<i64>,
        command: impl FnOnce(&ProjectStorage) -> Result<T>,
    ) -> Result<T> {
        let clean_revision = if self.dirty {
            None
        } else {
            Some(revision(self.db())?)
        };
        self.begin_edit()?;
        let result = command(self.db());
        if let Some(before) = clean_revision
            && revision(self.db()).is_ok_and(|after| after == before)
        {
            self.saved(self.base)?;
        }
        result
    }

    pub fn checkpoint(&mut self) -> Result<File> {
        if self.needs_reopen {
            return Err(DocumentError::RecoveryMismatch);
        }
        let mut snapshot = tempfile::tempfile_in(&self.directory)?;
        self.db
            .as_mut()
            .expect("open working database")
            .snapshot_to(&mut snapshot)?;
        Ok(snapshot)
    }

    pub fn saved(&mut self, digest: [u8; 32]) -> Result<()> {
        self.needs_reopen = true;
        fs::remove_file(self.directory.join("unsaved"))?;
        sync_dir(&self.directory)?;
        self.base = digest;
        self.dirty = false;
        self.needs_reopen = false;
        Ok(())
    }

    pub fn discard(mut self) -> Result<()> {
        drop(self.db.take());
        retire(&self.directory)?;
        Ok(())
    }
}

impl Drop for WorkingCopy {
    fn drop(&mut self) {
        if self.db.take().is_some() && !self.dirty {
            let _ = retire(&self.directory);
        }
    }
}

/// Detach before deleting so interruption never creates a half-recoverable DB.
fn retire(directory: &Path) -> io::Result<()> {
    let parent = directory.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let retired = tempfile::tempdir_in(parent)?;
    fs::rename(directory, retired.path().join("discarded"))?;
    sync_dir(parent)?;
    retired.close()
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
