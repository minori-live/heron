//! Shared I/O benchmark settings and float BWF fixtures.

use std::{f32::consts::TAU, path::Path, time::Duration};

use bwavfile::WaveWriter;
use criterion::Criterion;
use heron_project_document::audio_import::{broadcast_metadata, float_format};

pub fn io_group<'a>(
    criterion: &'a mut Criterion,
    name: &str,
) -> criterion::BenchmarkGroup<'a, criterion::measurement::WallTime> {
    let mut group = criterion.benchmark_group(name);
    group
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(10))
        .sample_size(10)
        .noise_threshold(0.10);
    group
}

/// Writes a float BWF fixture and returns its size in bytes.
pub fn write_float_fixture(path: &Path, sample_rate: u32, channels: usize, frames: usize) -> u64 {
    let mut writer = WaveWriter::create(path, float_format(sample_rate, channels))
        .expect("create benchmark BWF fixture");
    writer
        .write_broadcast_metadata(&broadcast_metadata(
            "benchmark",
            "Heron",
            "2026-01-01",
            "00:00:00",
            0,
            format!("A=PCM,F={sample_rate},W=32\r\n"),
        ))
        .expect("write benchmark BWF metadata");
    let mut audio = writer
        .audio_frame_writer()
        .expect("start benchmark fixture audio");
    let mut samples = Vec::with_capacity(frames.saturating_mul(channels));
    for frame in 0..frames {
        let phase = frame as f32 / sample_rate as f32 * 440.0 * TAU;
        for channel in 0..channels {
            samples.push(phase.sin() * (0.25 - channel as f32 * 0.002));
        }
    }
    audio
        .write_frames(&samples)
        .expect("write benchmark fixture samples");
    audio.end().expect("finish benchmark fixture");
    std::fs::metadata(path)
        .expect("inspect benchmark fixture")
        .len()
}
