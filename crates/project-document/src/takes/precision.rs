use sha2::{Digest, Sha256};
pub struct TpdfDither {
    state: u64,
}

impl TpdfDither {
    pub fn new(seed: &[u8]) -> Self {
        let digest = Sha256::digest(seed);
        let mut value = [0_u8; 8];
        value.copy_from_slice(&digest[..8]);
        Self {
            state: u64::from_le_bytes(value).max(1),
        }
    }

    fn uniform(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state >> 40) as f32 / (1_u32 << 24) as f32
    }

    pub fn apply(&mut self, sample: f32, bits: u32) -> f32 {
        let lsb = 1.0 / (1_u32 << (bits - 1)) as f32;
        (sample + (self.uniform() - self.uniform()) * lsb).clamp(-1.0, 1.0 - lsb)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordingPrecision {
    #[default]
    Float32,
    Pcm24,
    Pcm16,
}

impl RecordingPrecision {
    /// Keep floating-point capture journals intact so interrupted finalization can be retried.
    pub(super) fn encode(
        self,
        source: &mut std::fs::File,
        journal: &super::Take,
        directory: &std::path::Path,
    ) -> crate::Result<Option<tempfile::NamedTempFile>> {
        use bwavfile::{WaveFmt, WaveReader, WaveWriter};
        use std::io::{self, Seek};
        let bits = match self {
            Self::Float32 => return Ok(None),
            Self::Pcm16 => 16,
            Self::Pcm24 => 24,
        };
        source.rewind()?;
        let mut reader = WaveReader::new(source).map_err(io::Error::other)?;
        let mut metadata = reader
            .broadcast_extension()
            .map_err(io::Error::other)?
            .ok_or(crate::DocumentError::InvalidDocument)?;
        metadata.coding_history.push_str(&format!(
            "A=PCM,F={},W={bits},T=Heron final quantization\r\n",
            journal.sample_rate
        ));
        let width = usize::from(journal.channels);
        let format = match width {
            1 => WaveFmt::new_pcm_mono(journal.sample_rate, bits),
            2 => WaveFmt::new_pcm_stereo(journal.sample_rate, bits),
            _ => return Err(crate::DocumentError::InvalidDocument),
        };
        let mut temp = tempfile::NamedTempFile::new_in(directory)?;
        let mut wave = WaveWriter::new(temp.reopen()?, format).map_err(io::Error::other)?;
        wave.write_broadcast_metadata(&metadata)
            .map_err(io::Error::other)?;
        let mut sink = wave.audio_frame_writer().map_err(io::Error::other)?;
        let mut frames = reader.frame_length().map_err(io::Error::other)?;
        let mut reader = reader.audio_frame_reader().map_err(io::Error::other)?;
        let mut block = vec![0f32; 8192 * width];
        let mut noise = TpdfDither::new(&journal.id.as_bytes()[..32]);
        while frames > 0 {
            let n = frames.min(8192);
            let samples = &mut block[..n as usize * width];
            if reader.read_frames(samples).map_err(io::Error::other)? != n {
                return Err(crate::DocumentError::InvalidDocument);
            }
            for value in samples.iter_mut() {
                *value = noise.apply(*value, bits.into());
            }
            sink.write_frames(samples).map_err(io::Error::other)?;
            frames -= n;
        }
        sink.end().map_err(io::Error::other)?;
        temp.as_file_mut().rewind()?;
        Ok(Some(temp))
    }
}
