# Rust performance benchmarks

## Native project media layout

Run `cargo run --release -p heron-project-document --example media_layout -- <input.bwf> 4096` locally with a canonical audio fixture. Both candidates import the same bytes with full synchronization and publish a self-contained working snapshot. The script measures the stored file size, the extent layout's metadata-only save, and a deterministic trace of 64 KiB reads. It checks the digest of all returned bytes across both layouts. It creates temporary projects on the input volume. Allow room for the extent container, chunk working database, its journal and a sealed copy.

In the initial Windows MVCC run, the 1 GiB synthetic stereo BWF took 1.71 s to import and save as contiguous media and 26.27 s via chunked SQL LO. A gain-only save added 69,632 bytes in 26 ms. The extent reader took 77.9 ms total for 4,096 ranges, with p99 59 µs. The SQL `lo_get` reader took 19.07 s, with p99 8.56 ms. This test measures cached range I/O after import. The real device acceptance run measures callback underruns separately.

### Studio import and multitrack playback

Run `cargo run --release --locked -p heron-project-document --example studio_import -- <new-directory>`. The example writes a 1 GiB, 48 kHz stereo PCM16 WAV, times the same `StudioDocument::import_audio` call used by the desktop, saves, and prepares a 16-track arrangement. Each track plays 349.525 seconds from a different range of the same stereo float BWF. All tracks start together.

On a Windows Ryzen 9 5950X, importing 268,435,445 frames took 37.447 seconds and saving immediately afterward took 0.110 seconds. Fixture generation was outside the timed import. The canonical BWF occupied 2,147,499,944 bytes. The Windows process working set peaked at 24.54 MiB over the complete example. The saved project with all 16 regions occupied 2,148,061,096 bytes and reopening and checking its catalog took 0.104 seconds.

Set `HERON_BENCH_PROJECT` to the generated `multitrack.hrs` and `HERON_BENCH_DEVICE` to a native desktop `audio-device.json` for the intended audio interface. Run `cargo test --release --locked -p heron-native-desktop multitrack_device_playback -- --ignored --nocapture`. The test deploys the Studio graph, starts playback and prints transport frames, output callbacks, and XRUNs before playback, after one second and after a further 60 seconds.

The initial debug run with other compilation active reported 46 additional XRUNs across 6,000 output callbacks. WASAPI used 480 frames at 48 kHz with 512 requested. Investigation found that publishing the next decoded window could discard up to 250 ms of audio ahead of the playhead. Refill now retains the unread tail when publishing the next window.

With the corrected refill and the optimized build, the same physical output played 2,880,000 frames over 60 seconds with other compilation active. The callback counter advanced from 109 to 6,109 and the XRUN counter stayed at zero. The selected input was NDI Webcam Audio and the selected output was the K2723UD NVIDIA HDMI audio device. Both measurements used the 16-track fixture above and the same 480-frame WASAPI callback size.

Heron uses Criterion for repeatable microbenchmarks of the native mixer, render
path, media cache, and recorder. These results describe code performance on one
machine; they are not portable scores and do not run as a pull-request gate.
CI environments must never run performance tests: Criterion measurement,
realtime-factor thresholds, and throughput or latency score assertions stay
local.

The mixer pilot uses `fearless_simd` for bus accumulation and peak metering in
`process_block_with_sources`. Detect `Level` in `prepare_block_processing`
(outside the real-time path), keep block scratch behind that prepare step so
`process_frame` does not carry SIMD state, and keep scalar parity tests beside
the kernels. The Criterion `mixer_graph` suite covers both `process_frame` and
`process_block_with_sources` at matching track counts. Its `realtime_budget`
group is the block mixer at 8/32/128 tracks and buffer sizes 64/128/512.
`automation` compares settled faders with a gain change on every track.

`playback_graph` (in `heron-audio-engine`, behind `bench-internals`) is the
live `MixerRuntime::render_block` path: in-memory clips through the same block
mixer the device callback uses, including an idle-clip scan, a subnormal-sample
case, one second of offline mix and single-track freeze, and the input-rate
bridge. Offline bounce, track freeze, and that freeze/mix render enter the same
denormal-flush guard as the device callback, so the subnormal case should stay
near the matching normal-sample cost. `render_runtime` adds the same buffer
matrix plus a one-pole insert count. `RenderRuntime::render_block` calls each
insert once per block and flushes subnormals for the block, including the tail
after the one-million-frame clip ends. `render_frame` still advances one sample
at a time so musical position stays per frame; it is not the device or offline
path. `rubberband_src` measures offline and streaming Rubber Band R3 conversion.
`waveform_peaks` builds the multi-resolution peak pyramid. `project_graph`
round-trips a named MessagePack `PrepareGraphRequest`.

Real-time ids carry `budget=<microseconds>us`, the 48 kHz callback deadline for
that buffer (`frames * 1_000_000 / 48_000`). Deadline utilization is the
measured mean divided by that budget. A value above 1 overruns the buffer.

For native analysis stages and workload interpretation, see
[Plugin Analysis performance measurements](plugin-analysis-performance.md).

## Commands

Run `mise run bench:quick` for a short local sample or `mise run bench` for
all configured suites. Use `mise run bench:save` before an edit and
`mise run bench:compare` afterwards to compare against the `main` baseline.

Use a named suite to keep runs comparable. For example, measure the mixer
and save a local Criterion baseline before changing it.

```sh
cargo bench --locked --bench mixer_graph -- --save-baseline main
cargo bench --locked --bench mixer_graph -- --baseline main
```

Keep Criterion results in the ignored target directory on the same machine.
The allocation invariants are separate functional tests.

`heron-audio-engine` owns cpal streams and audio graph processing.
Development builds optimize that crate and its measured real-time dependency
closure at level 3. UI and orchestration crates use Cargo's default
unoptimized development profile with full debug information.

For compile-performance changes, record a clean build, warm workspace check,
single-file incremental check, predev duration, and fresh target size. Use the
same explicit host target for every comparison. A UI-only audio-host edit must
not rebuild `heron-audio-engine`, and a representative workflow regression over
10% requires investigation before merging.

## User-facing audio performance test

The packaged desktop application also exposes a short native DSP test from
**Help → Audio Performance Benchmark…**. Unlike the Criterion suite, this test
does not require a Rust toolchain or repository checkout. It renders three
reference mixer graphs on a native worker thread, then measures host request
latency and throughput. Each graph processes a deterministic stereo
signal through independent instances of the bundled Heron Gain VST3: 8 instances
for low-latency tracking, 32 for a production mix, and 64 for a dense session.
Using a bundled effect keeps results reproducible while including the real VST3
ABI, buffer adaptation, and plug-in scheduling path. The two suites run
sequentially so they do not distort each other. The report includes:

- p99 processing time, block budget, late blocks, sample rate, block size and
  VST3 instance count for each scenario
- worst p99 deadline utilization, overall real-time factor and elapsed time
- p50, p99 and operations per second for sequential requests, concurrent
  response routing and direct telemetry reads

The headline rating uses the lower score from deadline stability and host
requests. Debug builds show the request measurements for diagnostics and
base the rating on DSP alone.

Inspect p99 block times and missed deadlines for jitter. The bounded request
test uses 256-byte payloads, four warmups, fifty sequential echoes and thirty-two
concurrent requests. Telemetry uses the host snapshot. These measurements
describe the embedded host. Device stability requires a separate hardware run.
The bundled Gain workload cannot predict the cost of arbitrary third-party
synthesis, convolution or oversampling plug-ins.

Criterion writes an HTML index under each bench crate's `target/criterion`
directory (`dsp-core`, `dsp-render`, `dsp-resample`, `dsp-runtime`
and `audio-engine`). CSV measurements sit below the corresponding benchmark
directories. CPU groups report audio frames per second. Media and project-graph
groups also report bytes per second where the whole buffer is processed.

## Preparing a measurement

Record the following beside any result shared in an issue or pull request:

- commit SHA and whether the working tree was dirty;
- `rustc -Vv`;
- operating system, CPU model, RAM, and storage model;
- active power plan and whether the machine was on AC power;
- audio sample rate and benchmark command.

Use the same machine, Rust toolchain, target triple, power plan, and background
load for both sides of a comparison. Close the desktop application, browsers,
indexers and other sustained workloads. Warm up the suite before recording a baseline.

The stable CPU groups use a 3% noise threshold. Disk, writer, finalize, and seek
refill groups use a 10% threshold and are trend data: an apparent regression
must be reproduced before it is treated as actionable. The seek refill
benchmark intentionally includes worker wake-up and filesystem cache behavior;
it is not a claim about cold-disk latency.

## Deadline and throughput interpretation

For live playback, a block must finish before its buffer deadline. Average block
time and aggregate real-time factor can hide occasional slow blocks, so use p99
deadline utilization and deadline misses as the first stability signal. A p99
utilization of 30% means 99% of measured blocks completed within roughly 30% of
the available callback budget.

Sequential request latency measures how long one caller waits. Concurrent
throughput measures completed requests per unit time under queue pressure.
Record the payload and concurrency when comparing results.

At 48 kHz the engine must still sustain at least 48,000 rendered frames per
second; at 96 kHz it must sustain at least 96,000. Divide frame throughput by
sample rate to estimate real-time factor, but treat it as supporting context.

Criterion measures timing distributions, while the allocation integration test
enforces a separate invariant: after warm-up, mixer processing, in-memory
rendering, preview command consumption, and recording tap capture must not
allocate or free memory on the calling thread.
