use std::{
    fs,
    hint::black_box,
    path::Path,
    sync::{Arc, atomic::AtomicU32},
};

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use heron_audio_engine::recording::{RecorderController, RecordingStartConfig};
use heron_project_document::{StudioDocument, takes::RecordingPrecision};

mod common;

use common::{io_group, write_float_fixture};

/// Records `frames` frames through the engine's writer and returns the frames
/// it committed.
fn write_recording_session(
    path: &Path,
    sample_rate: u32,
    channels: usize,
    frames: usize,
    callback_frames: usize,
) -> i64 {
    let channels = channels as u32;
    // The tap captures while the transport state it was created with matches.
    let (controller, mut tap) =
        RecorderController::new(sample_rate, Arc::new(AtomicU32::new(0)), 0);
    controller
        .start(RecordingStartConfig {
            path: path.to_string_lossy().into_owned(),
            asset_id: "benchmark-writer".to_owned(),
            originator: "Heron benchmark".to_owned(),
            origination_date: "2026-01-01".to_owned(),
            origination_time: "00:00:00".to_owned(),
            time_reference: 0,
            sample_rate,
            channels,
        })
        .expect("start benchmark recording");
    let block = vec![0.125_f32; callback_frames * channels as usize];
    let mut written = 0;
    while written < frames {
        let take = callback_frames.min(frames - written);
        for frame in block[..take * channels as usize].chunks_exact(channels as usize) {
            tap.push(frame);
        }
        written += take;
    }
    controller
        .stop()
        .expect("stop benchmark recording")
        .frame_count
}

fn bench_writer(c: &mut Criterion) {
    let directory = tempfile::tempdir().expect("create writer directory");
    let output = directory.path().join("writer-session.bwf");
    let frames = 48_000_usize;
    let mut group = io_group(c, "audio-engine/recording/writer");
    group.throughput(Throughput::Elements(frames as u64));
    for &channels in &[2_usize, 8, 32] {
        group.bench_function(format!("channels={channels}/duration=1s"), |bencher| {
            bencher.iter(|| {
                black_box(write_recording_session(
                    &output, 48_000, channels, frames, 256,
                ))
            });
        });
    }
    group.finish();
}

fn prepare_take(
    input: &Path,
    rate: u32,
    precision: RecordingPrecision,
) -> (StudioDocument, [String; 1], tempfile::TempDir) {
    let directory = tempfile::tempdir().expect("create project directory");
    let root = directory.path();
    let document = StudioDocument::create(&root.join("capture.hrs"), &root.join("recovery"))
        .expect("create benchmark project");
    let take = document
        .reserve_audio_group_with_precision(
            &[("audio-1".into(), 2)],
            0,
            rate,
            precision,
            "benchmark",
        )
        .expect("reserve recording")
        .pop()
        .expect("one stereo take");
    fs::copy(input, take.capture_path).expect("stage captured audio");
    (document, [take.take.id], directory)
}

fn bench_finalize(c: &mut Criterion) {
    let directory = tempfile::tempdir().expect("create capture directory");
    let mut group = io_group(c, "audio-engine/recording/finalize");
    for rate in [48_000_u32, 44_100] {
        let frames = rate as usize * 10;
        let input = directory.path().join(format!("input-{rate}-stereo.bwf"));
        write_float_fixture(&input, rate, 2, frames);
        group.throughput(Throughput::Elements(frames as u64));
        for (label, precision) in [
            ("float32", RecordingPrecision::Float32),
            ("pcm24", RecordingPrecision::Pcm24),
            ("pcm16", RecordingPrecision::Pcm16),
        ] {
            group.bench_function(format!("{rate}/{label}/stereo-10s"), |bencher| {
                // Finalization is idempotent. Stage a fresh take outside each timed interval.
                bencher.iter_batched_ref(
                    || prepare_take(&input, rate, precision),
                    |(document, ids, _)| {
                        document
                            .finish_audio_group(ids)
                            .expect("finalize recording")
                    },
                    BatchSize::PerIteration,
                );
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench_writer, bench_finalize);
criterion_main!(benches);
