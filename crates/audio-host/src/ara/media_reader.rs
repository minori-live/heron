use std::io::BufReader;

use ara2_bridge_core::AraError;
use ara2_bridge_host::HostAudioReader;
use bwavfile::AudioFrameReader;
use heron_audio_engine::media::{MediaFile, MediaReader};

/// ARA calls readAudioSamples on non-realtime threads. Each reader pins its
/// immutable asset and owns its seek cursor and bounded unpacking buffer.
pub(super) struct FileAudioReader {
    reader: AudioFrameReader<BufReader<MediaReader>>,
    channels: usize,
    frames: i64,
    buffer: Vec<f32>,
}

impl FileAudioReader {
    pub(super) fn open(media: &MediaFile, frames: i64) -> Result<Self, AraError> {
        let wave = media
            .open_wave()
            .map_err(|_| AraError::Peer("could not open ARA waveform"))?;
        let channels = usize::from(wave.format.channel_count);
        let reader = wave
            .reader
            .audio_frame_reader()
            .map_err(|_| AraError::Peer("could not open ARA sample reader"))?;
        Ok(Self {
            reader,
            channels,
            frames,
            buffer: vec![0.0; 2048 * channels],
        })
    }

    fn read<T: From<f32> + Copy>(
        &mut self,
        position: i64,
        buffers: &mut [&mut [T]],
    ) -> Result<(), AraError> {
        let [left, right] = buffers else {
            return Err(AraError::InvalidArgument(
                "ARA audio requires stereo buffers",
            ));
        };
        if left.len() != right.len() {
            return Err(AraError::InvalidArgument("unequal ARA audio buffers"));
        }
        left.fill(T::from(0.0));
        right.fill(T::from(0.0));
        let frame = position.max(0);
        let start = if position < 0 {
            position.unsigned_abs().min(left.len() as u64) as usize
        } else {
            0
        };
        let available = self.frames.saturating_sub(frame).max(0) as u64;
        let count = available.min((left.len() - start) as u64) as usize;
        if count == 0 {
            return Ok(());
        }
        self.reader
            .locate(frame as u64)
            .map_err(|_| AraError::Peer("ARA source seek failed"))?;
        let mut written = 0;
        while written < count {
            let wanted = (count - written).min(self.buffer.len() / self.channels);
            let chunk = &mut self.buffer[..wanted * self.channels];
            if !matches!(self.reader.read_frames(chunk), Ok(read) if read == wanted as u64) {
                left.fill(T::from(0.0));
                right.fill(T::from(0.0));
                return Err(AraError::Peer("ARA source read failed"));
            }
            for (index, sample) in chunk.chunks_exact(self.channels).enumerate() {
                left[start + written + index] = T::from(sample[0]);
                right[start + written + index] = T::from(sample[usize::from(self.channels > 1)]);
            }
            written += wanted;
        }
        Ok(())
    }
}

impl HostAudioReader for FileAudioReader {
    fn channel_count(&self) -> usize {
        2
    }
    fn sample_count(&self) -> i64 {
        self.frames
    }
    fn read_f32(&mut self, position: i64, buffers: &mut [&mut [f32]]) -> Result<(), AraError> {
        self.read(position, buffers)
    }
    fn read_f64(&mut self, position: i64, buffers: &mut [&mut [f64]]) -> Result<(), AraError> {
        self.read(position, buffers)
    }
}
