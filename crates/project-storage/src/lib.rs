//! Transactional storage for working Heron documents.

mod large_object;
mod media;
mod sql_extension;

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use turso_core::{Database, LimboError, PlatformIO, SqliteDialect};

pub use turso_core::{Connection, Value};
pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error(transparent)]
    Engine(#[from] LimboError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("invalid storage or unsupported storage version")]
    InvalidFormat,
    #[error("working database requires MVCC journal mode")]
    JournalMode,
    #[error("working database path is not representable as UTF-8")]
    InvalidPath,
    #[error("database checkpoint did not complete")]
    Checkpoint,
    #[error("invalid large-object argument or descriptor")]
    InvalidArgument,
    #[error("large object does not exist")]
    MissingObject,
    #[error("large-object transaction aborted")]
    Aborted,
    #[error("could not register large-object SQL extension")]
    Registration,
}

pub struct ProjectStorage {
    db: Arc<Database>,
    path: PathBuf,
    source: Option<Arc<media::MediaSource>>,
}

impl ProjectStorage {
    /// Opens an exclusively owned working file, creating it if absent or empty.
    pub fn open_working(path: &Path) -> Result<Self> {
        let new = match path.metadata() {
            Ok(metadata) => metadata.len() == 0,
            Err(error) if error.kind() == io::ErrorKind::NotFound => true,
            Err(error) => return Err(error.into()),
        };
        let db = Database::open_file(
            Arc::new(PlatformIO::new()?),
            path.to_str().ok_or(StorageError::InvalidPath)?,
            Arc::new(SqliteDialect),
        )?;
        let conn = db.connect()?;
        if new {
            conn.execute("PRAGMA journal_mode=mvcc")?;
        }
        let mode = conn.pragma_query("journal_mode")?;
        if mode
            .first()
            .and_then(|r| r.first())
            .and_then(Value::to_text)
            != Some("mvcc")
        {
            return Err(StorageError::JournalMode);
        }
        conn.execute("PRAGMA synchronous=FULL")?;
        if new {
            conn.execute(include_str!("schema.sql"))?;
        }
        let rows = conn
            .prepare("SELECT version FROM heron_storage_format")?
            .run_collect_rows()?;
        if !matches!(rows.as_slice(), [row] if row.len() == 1 && row[0].as_int() == Some(1)) {
            return Err(StorageError::InvalidFormat);
        }
        conn.close()?;
        Ok(Self {
            db,
            path: path.to_owned(),
            source: None,
        })
    }

    /// Installs an independently opened handle to the immutable container byte ranges.
    pub fn set_media_source(&mut self, file: File) {
        self.source = Some(Arc::new(media::MediaSource::new(file)));
    }

    pub fn transaction(&self) -> Result<StorageTransaction<'_>> {
        self.begin("BEGIN CONCURRENT", false)
    }

    /// DDL requires an exclusive writer even in MVCC mode.
    pub fn schema_transaction(&mut self) -> Result<StorageTransaction<'_>> {
        self.begin("BEGIN IMMEDIATE", false)
    }

    pub fn read_transaction(&self) -> Result<StorageTransaction<'_>> {
        self.begin("BEGIN CONCURRENT", true)
    }

    /// Rebase an isolated database snapshot onto a compacted container. The
    /// caller copies each immutable base range before this transaction commits.
    /// Sparse pages and copy-on-write overlays retain their existing identities.
    pub fn relocate_media(
        &mut self,
        mut copy: impl FnMut(u64, u64) -> io::Result<u64>,
    ) -> Result<()> {
        let tx = self.transaction()?;
        let rows = tx.conn.prepare("SELECT oid,base_offset,base_length FROM pg_largeobject_metadata WHERE base_offset IS NOT NULL ORDER BY base_offset")?.run_collect_rows()?;
        let mut update = tx
            .conn
            .prepare("UPDATE pg_largeobject_metadata SET base_offset=?1 WHERE oid=?2")?;
        for row in rows {
            let [oid, offset, len] = row.as_slice() else {
                return Err(StorageError::InvalidFormat);
            };
            let unsigned = |v: &Value| {
                v.as_int()
                    .and_then(|n| u64::try_from(n).ok())
                    .ok_or(StorageError::InvalidFormat)
            };
            let destination = i64::try_from(copy(unsigned(offset)?, unsigned(len)?)?)
                .map_err(|_| StorageError::InvalidFormat)?;
            update.reset()?;
            update.bind_at(std::num::NonZeroUsize::MIN, Value::from_i64(destination))?;
            update.bind_at(std::num::NonZeroUsize::new(2).unwrap(), oid.clone())?;
            update.run_ignore_rows()?;
        }
        drop(update);
        tx.commit()
    }

    fn begin(&self, begin: &str, read_only: bool) -> Result<StorageTransaction<'_>> {
        let conn = self.db.connect()?;
        conn.execute("PRAGMA synchronous=FULL")?;
        if read_only {
            conn.execute("PRAGMA query_only=1")?;
        }
        conn.execute(begin)?;
        let state = Arc::new(Mutex::new(large_object::Objects::new(
            self.source.clone(),
            read_only,
        )));
        sql_extension::register(&conn, &state)?;
        Ok(StorageTransaction {
            conn,
            state,
            owner: std::marker::PhantomData,
            finished: false,
        })
    }

    /// Checkpoints a quiescent working copy and streams its standalone database image.
    pub fn snapshot_to(&mut self, mut target: impl Write) -> Result<u64> {
        let conn = self.db.connect()?;
        conn.execute("PRAGMA synchronous=FULL")?;
        let rows = conn.pragma_query("wal_checkpoint(TRUNCATE)")?;
        if rows.first().and_then(|r| r.first()).and_then(Value::as_int) != Some(0) {
            return Err(StorageError::Checkpoint);
        }
        conn.close()?;
        Ok(io::copy(&mut File::open(&self.path)?, &mut target)?)
    }
}

pub struct StorageTransaction<'a> {
    conn: Arc<Connection>,
    state: Arc<Mutex<large_object::Objects>>,
    owner: std::marker::PhantomData<&'a ProjectStorage>,
    finished: bool,
}

impl StorageTransaction<'_> {
    /// Native repository access. The transaction owns BEGIN, COMMIT and ROLLBACK.
    pub fn connection(&self) -> &Arc<Connection> {
        &self.conn
    }

    pub fn create_extent(&self, offset: u64, length: u64) -> Result<u32> {
        let mut state = self.state.lock().map_err(|_| StorageError::Aborted)?;
        let result = state.create_extent(&self.conn, offset, length);
        if result.is_err() {
            state.aborted = true;
        }
        result
    }

    /// A range can be sent directly to the audio host only while all its bytes
    /// still come from the contiguous source.
    pub fn contiguous_extent(&self, oid: u32) -> Result<Option<(u64, u64)>> {
        large_object::contiguous_extent(&self.conn, oid)
    }

    /// Grants this transaction's SQL lo_export access to exactly one output path.
    pub fn allow_export(&self, destination: &Path) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| StorageError::Aborted)?;
        state.export_destination = Some(destination.to_owned());
        Ok(())
    }

    pub fn commit(mut self) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| StorageError::Aborted)?;
        state.finish(&self.conn)?;
        self.conn.execute("COMMIT")?;
        self.finished = true;
        Ok(())
    }

    pub fn rollback(mut self) -> Result<()> {
        // A conflicting nested write may already have aborted its outer MVCC transaction.
        if !self.conn.get_auto_commit() {
            self.conn.execute("ROLLBACK")?;
        }
        self.finished = true;
        Ok(())
    }
}

impl Drop for StorageTransaction<'_> {
    fn drop(&mut self) {
        if !self.finished && !self.conn.get_auto_commit() {
            let _ = self.conn.execute("ROLLBACK");
        }
        // Invalidate any prepared statements/descriptor contexts retained by a native caller.
        let _ = self.conn.close();
    }
}
