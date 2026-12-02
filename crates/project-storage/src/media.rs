use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Mutex;

use crate::{Result, StorageError};

pub(crate) struct MediaSource(Mutex<File>);

impl MediaSource {
    pub(crate) fn new(file: File) -> Self {
        Self(Mutex::new(file))
    }

    pub(crate) fn check(&self, offset: u64, length: u64) -> Result<()> {
        let file = self.0.lock().map_err(|_| StorageError::Aborted)?;
        let file_len = file.metadata()?.len();
        if offset.checked_add(length).is_none_or(|end| end > file_len) {
            return Err(StorageError::InvalidArgument);
        }
        Ok(())
    }

    pub(crate) fn read(&self, offset: u64, out: &mut [u8]) -> Result<()> {
        let mut file = self.0.lock().map_err(|_| StorageError::Aborted)?;
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(out)?;
        Ok(())
    }
}
