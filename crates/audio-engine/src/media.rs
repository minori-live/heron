//! Seekable, asset-relative access to a complete BWF or RF64 stream.

use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

use bwavfile::{CommonFormat, WaveFmt, WaveReader};
use heron_dsp_runtime::protocol::MediaFileRange;

/// An open backing file and immutable byte interval. Each decoder has its own
/// cursor. Replacing a saved project cannot redirect an outstanding reader.
#[derive(Clone)]
pub struct MediaFile {
    file: Arc<File>,
    start: u64,
    length: u64,
}

impl MediaFile {
    pub fn open(path: impl AsRef<Path>, range: Option<&MediaFileRange>) -> io::Result<Self> {
        Self::from_file(Arc::new(File::open(path)?), range)
    }

    /// A document service can pass its already pinned generation handle here.
    pub fn from_file(file: Arc<File>, range: Option<&MediaFileRange>) -> io::Result<Self> {
        let file_len = file.metadata()?.len();
        let (start, length) = if let Some(range) = range {
            if range.asset_id.is_empty()
                || range
                    .offset
                    .checked_add(range.length)
                    .is_none_or(|end| end > file_len)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid media file range",
                ));
            }
            (range.offset, range.length)
        } else {
            (0, file_len)
        };
        Ok(Self {
            file,
            start,
            length,
        })
    }

    pub fn byte_len(&self) -> u64 {
        self.length
    }

    pub fn reader(&self) -> MediaReader {
        MediaReader {
            source: self.clone(),
            position: 0,
        }
    }

    pub fn open_wave(&self) -> io::Result<MediaWave> {
        let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let mut reader = WaveReader::new(BufReader::new(self.reader())).map_err(invalid)?;
        let format = reader.format().map_err(invalid)?;
        let supported = matches!(
            (format.common_format(), format.bits_per_sample),
            (CommonFormat::IntegerPCM, 8 | 16 | 24 | 32) | (CommonFormat::IeeeFloatPCM, 32)
        );
        if !supported
            || format.channel_count == 0
            || format.sample_rate == 0
            || u32::from(format.block_alignment)
                != u32::from(format.channel_count) * u32::from(format.bits_per_sample / 8)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid PCM format",
            ));
        }
        let frames = reader.frame_length().map_err(invalid)?;
        if frames > self.length / u64::from(format.block_alignment) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "audio data exceeds media range",
            ));
        }
        Ok(MediaWave {
            reader,
            format,
            frames,
        })
    }
}

pub struct MediaWave {
    pub reader: WaveReader<BufReader<MediaReader>>,
    pub format: WaveFmt,
    pub frames: u64,
}

pub struct MediaReader {
    source: MediaFile,
    position: u64,
}

impl Read for MediaReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.source.length - self.position;
        let count = buf
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        if count == 0 {
            return Ok(0);
        }
        let offset = self.source.start + self.position;
        #[cfg(unix)]
        let read =
            std::os::unix::fs::FileExt::read_at(&*self.source.file, &mut buf[..count], offset)?;
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(
            &*self.source.file,
            &mut buf[..count],
            offset,
        )?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "media file truncated",
            ));
        }
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for MediaReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
            SeekFrom::End(offset) => self.source.length.checked_add_signed(offset),
        };
        self.position = target
            .filter(|pos| *pos <= self.source.length)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "seek outside media file range")
            })?;
        Ok(self.position)
    }
}
