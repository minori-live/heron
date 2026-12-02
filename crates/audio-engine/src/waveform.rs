//! Multiresolution PCM peaks for the native editor and the desktop addon.
use std::io;

use crate::media::MediaFile;

const BASE_FRAMES: usize = 64;
const LEVEL_FACTOR: usize = 4;
const SCAN_FRAMES: usize = BASE_FRAMES * 64;

pub struct WaveformLevel {
    pub frames_per_bucket: u32,
    /// Per bucket, a minimum and maximum for each interleaved source channel.
    pub peaks: Vec<f32>,
}

pub struct Waveform {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    pub levels: Vec<WaveformLevel>,
}

/// Read a whole asset with bounded PCM scratch. Only the peaks scale with duration.
pub fn analyze(source: &MediaFile) -> io::Result<Waveform> {
    let wave = source.open_wave()?;
    let mut reader = wave.reader.audio_frame_reader().map_err(io::Error::other)?;
    let channels = usize::from(wave.format.channel_count);
    let mut block = vec![0.0; SCAN_FRAMES * channels];
    let mut remaining = wave.frames;
    let mut base = Vec::new();
    while remaining > 0 {
        let count = remaining.min(SCAN_FRAMES as u64) as usize;
        let samples = &mut block[..count * channels];
        let read = reader.read_frames(samples).map_err(io::Error::other)?;
        if read != count as u64 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated waveform audio",
            ));
        }
        append_base(&mut base, samples, channels);
        remaining -= read;
    }
    Ok(Waveform {
        sample_rate: wave.format.sample_rate,
        channels: wave.format.channel_count,
        frames: wave.frames,
        levels: pyramid(base, channels),
    })
}

pub fn levels_from_interleaved(samples: &[f32], channels: usize) -> Vec<WaveformLevel> {
    if channels == 0 {
        return Vec::new();
    }
    let whole_frames = samples.len() / channels;
    let mut base = Vec::new();
    append_base(&mut base, &samples[..whole_frames * channels], channels);
    pyramid(base, channels)
}

fn append_base(out: &mut Vec<f32>, samples: &[f32], channels: usize) {
    for chunk in samples.chunks(BASE_FRAMES * channels) {
        for channel in 0..channels {
            let mut min = 1.0_f32;
            let mut max = -1.0_f32;
            for frame in chunk.chunks_exact(channels) {
                let value = frame[channel];
                let value = if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                min = min.min(value);
                max = max.max(value);
            }
            out.extend([min, max]);
        }
    }
}

fn pyramid(mut values: Vec<f32>, channels: usize) -> Vec<WaveformLevel> {
    let stride = channels * 2;
    let mut levels = Vec::new();
    let mut width = BASE_FRAMES as u32;
    while !values.is_empty() {
        let buckets = values.len() / stride;
        levels.push(WaveformLevel {
            frames_per_bucket: width,
            peaks: values,
        });
        let Some(next_width) = width.checked_mul(LEVEL_FACTOR as u32) else {
            break;
        };
        if buckets <= 1 {
            break;
        }
        let previous = &levels[levels.len() - 1].peaks;
        values = Vec::with_capacity(buckets.div_ceil(LEVEL_FACTOR) * stride);
        for group in previous.chunks(LEVEL_FACTOR * stride) {
            for channel in 0..channels {
                let mut min = 1.0_f32;
                let mut max = -1.0_f32;
                for bucket in group.chunks_exact(stride) {
                    min = min.min(bucket[2 * channel]);
                    max = max.max(bucket[2 * channel + 1]);
                }
                values.extend([min, max]);
            }
        }
        width = next_width;
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::levels_from_interleaved;

    #[test]
    fn base_waveform_uses_exact_multichannel_extrema_and_sanitizes_samples() {
        let mut samples = vec![0.0_f32; 65 * 3];
        samples[0..3].copy_from_slice(&[-1.0, 0.25, f32::NAN]);
        samples[63 * 3..63 * 3 + 3].copy_from_slice(&[0.5, f32::INFINITY, -0.75]);
        samples[64 * 3..64 * 3 + 3].copy_from_slice(&[0.125, -0.5, 1.5]);
        let levels = levels_from_interleaved(&samples, 3);
        assert_eq!(
            levels[0].peaks,
            [
                -1.0, 0.5, 0.0, 0.25, -0.75, 0.0, 0.125, 0.125, -0.5, -0.5, 1.0, 1.0
            ]
        );
        assert_eq!(levels[1].peaks, [-1.0, 0.5, -0.5, 0.25, -0.75, 1.0]);
    }
}
