//! Append-only Studio saves. Two independently checksummed roots refer to sealed
//! database snapshots. Audio extents have stable offsets across in-place saves.
mod root;

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use sha2::{Digest, Sha256};
use thiserror::Error;

use root::{DATA_START, Root};

#[derive(Debug, Error)]
pub enum ContainerError {
    #[error("project I/O failed")]
    Io(#[from] io::Error),
    #[error("project already has a writer")]
    Busy,
    #[error("project has no intact saved generation")]
    InvalidRoot,
    #[error("unsupported Studio container version {0}")]
    UnsupportedVersion(u32),
    #[error("invalid project extent")]
    InvalidExtent,
    #[error("project extent checksum mismatch")]
    Checksum,
    #[error("unexpected saved generation")]
    StaleGeneration,
    #[error("reopen the project to reconcile a previous save")]
    UncertainCommit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    pub offset: u64,
    pub length: u64,
    pub digest: [u8; 32],
}

impl Extent {
    fn check(&self, limit: u64) -> Result<(), ContainerError> {
        if self.offset < DATA_START
            || self
                .offset
                .checked_add(self.length)
                .is_none_or(|end| end > limit)
        {
            return Err(ContainerError::InvalidExtent);
        }
        Ok(())
    }
}

/// A reader pins the opened file and selected root, including when a newer
/// generation is published. Offsets in its manifest belong to this file.
pub struct SavedProject {
    file: File,
    root: Root,
}

impl SavedProject {
    pub fn open(path: &Path) -> Result<Self, ContainerError> {
        let mut file = File::open(path)?;
        let root = Root::load(&mut file)?;
        Ok(Self { file, root })
    }

    pub fn generation(&self) -> u64 {
        self.root.generation
    }

    pub fn snapshot_digest(&self) -> [u8; 32] {
        self.root.snapshot.digest
    }

    pub fn copy_snapshot(&mut self, to: impl Write) -> Result<(), ContainerError> {
        copy_verified(&mut self.file, self.root.snapshot, to)
    }

    /// Stream a complete asset for export or integrity validation.
    pub fn copy_asset(&mut self, asset: Extent, to: impl Write) -> Result<(), ContainerError> {
        asset.check(self.root.snapshot.offset)?;
        copy_verified(&mut self.file, asset, to)
    }
}

pub struct ProjectWriter {
    file: File,
    generation: u64,
    uncertain: bool,
}

impl ProjectWriter {
    /// Creates a new file exclusively. The first publish makes it openable.
    pub fn create_new(path: &Path) -> Result<Self, ContainerError> {
        let file = open_writer(path, true)?;
        file.set_len(DATA_START)?;
        Ok(Self {
            file,
            generation: 0,
            uncertain: false,
        })
    }

    pub fn open(path: &Path) -> Result<Self, ContainerError> {
        let mut file = open_writer(path, false)?;
        let root = Root::load(&mut file)?;
        Ok(Self {
            file,
            generation: root.generation,
            uncertain: false,
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// A failed append can leave unreachable bytes after the last saved root.
    pub fn append_media(&mut self, source: impl Read) -> Result<Extent, ContainerError> {
        self.ensure_writable()?;
        append(&mut self.file, source)
    }

    /// Seal media bytes before publishing references in a working database.
    pub fn sync_media(&self) -> Result<(), ContainerError> {
        self.ensure_writable()?;
        Ok(self.file.sync_data()?)
    }

    /// The caller supplies a sealed database image for exactly one revision.
    /// Publish the root only after both its snapshot and all preceding media
    /// are durable. After an uncertain root write a new open resolves the result.
    pub fn publish(&mut self, expected: u64, snapshot: impl Read) -> Result<u64, ContainerError> {
        self.ensure_writable()?;
        if expected != self.generation {
            return Err(ContainerError::StaleGeneration);
        }
        let generation = expected.checked_add(1).ok_or(ContainerError::InvalidRoot)?;
        let snapshot = append(&mut self.file, snapshot)?;
        if snapshot.length == 0 {
            return Err(ContainerError::InvalidExtent);
        }
        self.file.sync_all()?;
        self.uncertain = true;
        Root {
            generation,
            snapshot,
        }
        .write(&mut self.file)?;
        self.file.sync_all()?;
        self.generation = generation;
        self.uncertain = false;
        Ok(generation)
    }

    fn ensure_writable(&self) -> Result<(), ContainerError> {
        if self.uncertain {
            Err(ContainerError::UncertainCommit)
        } else {
            Ok(())
        }
    }
}

fn open_writer(path: &Path, create: bool) -> Result<File, ContainerError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(create);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ. File::lock on Windows would also block independent
        // playback reads. Denying competing write opens leaves readers usable.
        options.share_mode(1);
    }
    let file = options.open(path).map_err(|err| {
        #[cfg(windows)]
        if err.raw_os_error() == Some(32) {
            return ContainerError::Busy;
        }
        ContainerError::Io(err)
    })?;
    #[cfg(not(windows))]
    file.try_lock().map_err(|err| match err {
        std::fs::TryLockError::WouldBlock => ContainerError::Busy,
        std::fs::TryLockError::Error(err) => ContainerError::Io(err),
    })?;
    Ok(file)
}

fn append(file: &mut File, source: impl Read) -> Result<Extent, ContainerError> {
    let offset = file.seek(SeekFrom::End(0))?;
    let (length, digest) = match copy_hashed(source, &mut *file) {
        Ok(result) => result,
        Err(error) => {
            // Only this append owns the bytes beyond its starting offset.
            // Published generations and other pinned readers end before it.
            file.set_len(offset)?;
            return Err(error.into());
        }
    };
    Ok(Extent {
        offset,
        length,
        digest,
    })
}

fn copy_verified(file: &mut File, extent: Extent, to: impl Write) -> Result<(), ContainerError> {
    file.seek(SeekFrom::Start(extent.offset))?;
    let (length, digest) = copy_hashed(file.take(extent.length), to)?;
    if length != extent.length || digest != extent.digest {
        return Err(ContainerError::Checksum);
    }
    Ok(())
}

fn copy_hashed(mut source: impl Read, mut dest: impl Write) -> io::Result<(u64, [u8; 32])> {
    let mut buffer = vec![0; 64 * 1024];
    let mut sha = Sha256::new();
    let mut length = 0u64;
    loop {
        let n = match source.read(&mut buffer) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if n == 0 {
            return Ok((length, sha.finalize().into()));
        }
        dest.write_all(&buffer[..n])?;
        sha.update(&buffer[..n]);
        length = length
            .checked_add(n as u64)
            .ok_or(io::ErrorKind::InvalidData)?;
    }
}
