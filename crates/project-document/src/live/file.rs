use crate::working::WorkingCopy;
use crate::{DocumentError, OpenMode, Result};
use heron_project_storage::ProjectStorage;
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

pub(super) struct LiveFile {
    path: PathBuf,
    locked: File,
}

impl LiveFile {
    pub fn create(path: &Path, recovery: &Path) -> Result<(Self, WorkingCopy)> {
        check_extension(path)?;
        let dir = parent(path);
        let staging = tempfile::tempdir_in(dir)?;
        let mut db = ProjectStorage::open_working(&staging.path().join("seed"))?;
        let tx = db.schema_transaction()?;
        tx.connection().execute(include_str!("schema.sql"))?;
        tx.commit()?;
        let temporary_path = staging.path().join("saved");
        let mut file = open_writer(&temporary_path, true)?;
        db.snapshot_to(&mut file)?;
        file.sync_all()?;
        publish(&file, &temporary_path, path, false)?;
        sync_directory(dir)?;
        Self::from_locked(path, recovery, OpenMode::Ask, file)
    }

    pub fn open(path: &Path, recovery: &Path, mode: OpenMode) -> Result<(Self, WorkingCopy)> {
        check_extension(path)?;
        let file = open_writer(path, false)?;
        // The caller could have opened the previous inode just before another
        // writer atomically replaced it and released the previous lock.
        if Handle::from_file(file.try_clone()?)? != Handle::from_path(path)? {
            return Err(DocumentError::Conflict);
        }
        Self::from_locked(path, recovery, mode, file)
    }

    fn from_locked(
        path: &Path,
        recovery: &Path,
        mode: OpenMode,
        mut file: File,
    ) -> Result<(Self, WorkingCopy)> {
        let path = path.canonicalize()?;
        file.rewind()?;
        let mut header = [0; 16];
        file.read_exact(&mut header)?;
        if &header[..8] == b"HRSTUDIO" {
            return Err(DocumentError::WrongKind);
        }
        if &header != b"SQLite format 3\0" && crate::is_legacy_archive(&mut file)? {
            return Err(DocumentError::LegacyArchive);
        }
        let base = digest(&mut file)?;
        file.rewind()?;
        let working = WorkingCopy::open_snapshot(
            &path,
            recovery,
            "live",
            base,
            mode,
            |target| {
                io::copy(&mut file, target)?;
                Ok(())
            },
            |db| super::repository::validate(&db.read_transaction()?),
        )?;
        Ok((Self { path, locked: file }, working))
    }

    pub fn save(&mut self, working: &mut WorkingCopy) -> Result<()> {
        if !working.has_edits() {
            return Ok(());
        }
        let mut snapshot = working.checkpoint()?;
        snapshot.rewind()?;
        let dir = parent(&self.path);
        let staging = tempfile::tempdir_in(dir)?;
        let temporary_path = staging.path().join("saved");
        let mut locked = open_writer(&temporary_path, true)?;
        io::copy(&mut snapshot, &mut locked)?;
        locked.set_permissions(self.locked.metadata()?.permissions())?;
        let digest = digest(&mut locked)?;
        locked.sync_all()?;
        // Hold locks on both identities across publication. Only after replacement
        // can the old inode and its lock be retired.
        publish(&locked, &temporary_path, &self.path, true)?;
        self.locked = locked;
        sync_directory(dir)?;
        working.saved(digest)
    }

    pub fn save_copy(working: &mut WorkingCopy, path: &Path) -> Result<()> {
        check_extension(path)?;
        let mut snapshot = working.checkpoint()?;
        snapshot.rewind()?;
        let directory = parent(path);
        let staging = tempfile::tempdir_in(directory)?;
        let temporary_path = staging.path().join("copy");
        let mut locked = open_writer(&temporary_path, true)?;
        io::copy(&mut snapshot, &mut locked)?;
        locked.sync_all()?;
        publish(&locked, &temporary_path, path, false)?;
        sync_directory(directory)?;
        Ok(())
    }
}

fn check_extension(path: &Path) -> Result<()> {
    if !path
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("hrl"))
    {
        return Err(DocumentError::WrongKind);
    }
    Ok(())
}

fn digest(file: &mut File) -> io::Result<[u8; 32]> {
    file.rewind()?;
    let mut sha = Sha256::new();
    let mut buffer = vec![0; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(sha.finalize().into());
        }
        sha.update(&buffer[..n]);
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn open_writer(path: &Path, create: bool) -> Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create_new(create);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_DELETE. Ordinary copies can read the
        // saved file while replacement publishes the independently locked inode.
        use windows_sys::Win32::{
            Foundation::{GENERIC_READ, GENERIC_WRITE},
            Storage::FileSystem::DELETE,
        };
        opts.share_mode(1 | 4)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE);
    }
    let file = opts.open(path).map_err(|error| {
        #[cfg(windows)]
        if error.raw_os_error() == Some(32) {
            return heron_project_container::ContainerError::Busy.into();
        }
        DocumentError::Io(error)
    })?;
    #[cfg(not(windows))]
    file.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => {
            DocumentError::Container(heron_project_container::ContainerError::Busy)
        }
        std::fs::TryLockError::Error(error) => DocumentError::Io(error),
    })?;
    Ok(file)
}

#[cfg(not(windows))]
fn publish(_: &File, from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    if replace {
        std::fs::rename(from, to)
    } else {
        std::fs::hard_link(from, to)
    }
}

#[cfg(windows)]
fn publish(file: &File, _: &Path, to: &Path, replace: bool) -> io::Result<()> {
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
    use windows_sys::Win32::{
        Storage::FileSystem::{FILE_RENAME_INFO, FileRenameInfoEx, SetFileInformationByHandle},
        System::WindowsProgramming::{
            FILE_RENAME_FLAG_POSIX_SEMANTICS, FILE_RENAME_FLAG_REPLACE_IF_EXISTS,
        },
    };
    let path = std::path::absolute(to)?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let name_bytes = u32::try_from(
        wide.len()
            .checked_mul(2)
            .ok_or(io::ErrorKind::InvalidInput)?,
    )
    .map_err(|_| io::ErrorKind::InvalidInput)?;
    let byte_len = std::mem::size_of::<FILE_RENAME_INFO>()
        .checked_add(name_bytes as usize)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let dw_len = u32::try_from(byte_len).map_err(|_| io::ErrorKind::InvalidInput)?;
    // A word buffer aligns the HANDLE member and leaves space for the flexible UTF-16 tail.
    let mut buffer = vec![0usize; byte_len.div_ceil(std::mem::size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: info is aligned and zero-initialized. byte_len includes the
    // complete C header and name, and both the file and buffer outlive this call.
    let ok = unsafe {
        (*info).Anonymous.Flags = if replace {
            FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS
        } else {
            0
        };
        (*info).FileNameLength = name_bytes;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr(),
            (&raw mut (*info).FileName).cast::<u16>(),
            wide.len(),
        );
        SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfoEx, info.cast(), dw_len)
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
