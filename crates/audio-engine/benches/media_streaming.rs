use std::{hint::black_box, path::Path, time::Duration};

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use heron_audio_engine::bench_support::{StreamingHarness, decode_clip};

mod common;

use common::{io_group, write_float_fixture};

fn bench_decode(c: &mut Criterion) {
    let directory = tempfile::tempdir().expect("create decode directory");
    let mut group = io_group(c, "audio-engine/media_streaming/decode");
    for (format, channels) in [("mono-10s", 1), ("stereo-10s", 2)] {
        let path = directory.path().join(format!("{format}.bwf"));
        let bytes = write_float_fixture(&path, 44_100, channels, 44_100 * 10);
        assert!(bytes < 32 * 1024 * 1024);
        group.throughput(Throughput::Bytes(bytes));
        for &target_rate in &[44_100_u32, 48_000] {
            group.bench_with_input(
                BenchmarkId::new(format, format!("44100-to-{target_rate}")),
                &target_rate,
                |bencher, target| {
                    bencher.iter(|| {
                        black_box(decode_clip(black_box(path_text(&path)), black_box(*target)))
                    });
                },
            );
        }
    }
    group.finish();
}

fn path_text(path: &Path) -> &str {
    path.to_str().expect("benchmark path is UTF-8")
}

fn bench_streaming(c: &mut Criterion) {
    let directory = tempfile::tempdir().expect("create streaming directory");
    let large = directory.path().join("large-48k-stereo.bwf");
    let bytes = write_float_fixture(&large, 48_000, 2, 48_000 * 96);
    assert!(bytes > 32 * 1024 * 1024);
    let block_frames = 256_usize;
    let mut cached = StreamingHarness::open(path_text(&large), 48_000, block_frames);

    let mut cached_group = c.benchmark_group("audio-engine/media_streaming/cached_window");
    cached_group
        .warm_up_time(Duration::from_secs(3))
        .measurement_time(Duration::from_secs(5))
        .sample_size(100)
        .noise_threshold(0.03)
        .throughput(Throughput::Elements(block_frames as u64));
    cached_group.bench_function("stereo/block=256", |bencher| {
        bencher.iter(|| black_box(cached.read_cached_block()));
    });
    cached_group.finish();

    let mut seek = StreamingHarness::open(path_text(&large), 48_000, 1);
    let mut seek_group = io_group(c, "audio-engine/media_streaming/seek_refill");
    let targets = [48_000_usize * 8, 48_000 * 48, 48_000 * 88];
    let mut target_index = 0_usize;
    seek_group.bench_function("worker-refill/large-stereo", |bencher| {
        bencher.iter(|| {
            let target = targets[target_index % targets.len()];
            target_index += 1;
            black_box(seek.seek_and_refill(black_box(target)))
        });
    });
    seek_group.finish();
}

criterion_group!(benches, bench_decode, bench_streaming);
criterion_main!(benches);
