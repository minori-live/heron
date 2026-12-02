# Rust performance benchmarks

## Native project media layout

Run `cargo run --release -p heron-project-document --example media_layout -- <input.bwf> 4096` locally with a canonical audio fixture. Both candidates import the same bytes with full synchronization and publish a self-contained working snapshot. The script measures the stored file size, the extent layout's metadata-only save, and a deterministic trace of 64 KiB reads. It checks the digest of all returned bytes across both layouts. It creates temporary projects on the input volume. Allow room for the extent container, chunk working database, its journal and a sealed copy.

In the initial Windows MVCC run, the 1 GiB synthetic stereo BWF took 1.71 s to import and save as contiguous media and 26.27 s via chunked SQL LO. A gain-only save added 69,632 bytes in 26 ms. The extent reader took 77.9 ms total for 4,096 ranges, with p99 59 µs. The SQL `lo_get` reader took 19.07 s, with p99 8.56 ms. This test measures cached range I/O after import. The real device acceptance run measures callback underruns separately.

### Studio import and multitrack playback

On a Windows Ryzen 9 5950X, each run imported the same 64 MiB WAV into a fresh 48 kHz project on `C:` and immediately saved it. The Electron path used `AudioImportService.import([wav], operationId)` with `AssetMaterializer`, the built `project-worker.mjs`, and `ProjectService.save()`. The native path sent `import-audio` and `save` through `NativeStudioSession` to `StudioDocument`. Each run used a fresh Node 26.13.1 process with Heron 0.9.1, PGlite 0.5.17 and Turso core 0.8.4. Fixture generation, project creation and UI were outside the timers. The WAV had a 44-byte header and 16,777,205 stereo PCM16 frames with both channels set to `round(327 × sin(2π × (frame % 128) / 128))` at 48 kHz. Both paths returned the expected frame count.

| DSP add-on | Application storage path | WAV import, runs 1 / 2 | Immediate save, runs 1 / 2 |
| ---------- | ------------------------ | ---------------------: | -------------------------: |
| Release    | Electron / PGlite        |        2.533 / 2.599 s |            1.254 / 1.417 s |
| Release    | Native Studio / Turso    |        1.895 / 2.172 s |            0.031 / 0.056 s |
| Debug      | Electron / PGlite        |        8.393 / 8.598 s |            0.778 / 1.110 s |
| Debug      | Native Studio / Turso    |      10.670 / 11.615 s |            0.043 / 0.040 s |

Both paths used the same binary within each build profile. The release run at `c9125e24` used `cargo build --release --locked --jobs 2 -p heron-dsp-node --lib` and set `NAPI_RS_NATIVE_LIBRARY_PATH` to a `.node` copy of `target/release/heron_dsp_node.dll`. The four processes ran in native, Electron, Electron, native order. Six Rust compiler processes were active at the start of each run, and average host CPU usage during import and save ranged from 37% to 54%. The debug measurements used `a8db6087`.

The same release binary and application paths also processed a **1 GiB WAV once per storage path**. Extending the 128-frame repeating signal above to 268,435,445 stereo frames produced 2,147,499,944 bytes of canonical float32 BWF. Electron ran first with 86 GiB of free physical memory and 36% average host CPU usage. Native Studio followed with 90 GiB free and 24% average host CPU usage. A separate process reopened each saved file with a fresh profile and verified the frame count and original source SHA-256 from the saved catalog.

| Application storage path | WAV import | Immediate save |   Saved `.hrs` file |
| ------------------------ | ---------: | -------------: | ------------------: |
| Electron / PGlite        |   39.279 s |        8.721 s | 1,055,959,040 bytes |
| Native Studio / Turso    |   27.747 s |        0.041 s | 2,147,966,888 bytes |

In a separate native debug import with other compilation active, file size sampling observed the complete 64 MiB source snapshot at 1.46 s, 128 MiB of decoded float32 BWF at 8.62 s, and the first `.hrs` growth at 9.28 s. The project reached its final import size at 13.46 s and the call returned at 13.49 s. The longest gap between observations was 0.65 s.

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

For native analysis stages, plug-in preparation, report transport, and chart
latency, see [Plugin Analysis performance measurements](plugin-analysis-performance.md).

## Commands

```text
mise run bench:quick
mise run bench
mise run bench:save
mise run bench:compare
```

`mise run bench:save` stores a baseline named `main` under each crate's
`target/criterion` directory. `mise run bench:compare` compares against those
baselines. The directories are ignored by Git and should not be copied between
machines. `mise run check` compiles every benchmark without measuring it and
runs the real-time allocation invariants.

The live cpal runtime and graph renderer live in `heron-audio-engine`.
Development builds optimize that crate and its measured real-time dependency
closure at level 3; UI, IPC, NAPI, and orchestration crates use Cargo's default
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
reference mixer graphs on a native worker thread, then measures the local N-API
bridge. Each graph processes a deterministic stereo
signal through independent instances of the bundled Heron Gain VST3: 8 instances
for low-latency tracking, 32 for a production mix, and 64 for a dense session.
Using a bundled effect keeps results reproducible while including the real VST3
ABI, buffer adaptation, and plug-in scheduling path. The two suites run
sequentially so they do not distort each other. The report includes:

- p95, p99, maximum block processing time, deadline utilization, and deadline
  misses for low-latency tracking, production mix, and dense-session scenarios,
  including the VST3 instance count for each;
- real-time factor as a secondary diagnostic rather than the score;
- inline sequential request/reply latency;
- concurrent in-process request routing and direct telemetry read throughput;
- debug/release profile, resolved Tokio runtime settings, and the actual
  MessagePack body size;
- the processor, logical-core count, platform, and measurement time.

The headline rating uses the worse of p99 block-deadline stability and the
release native-bridge targets. Debug bridge numbers are explicitly diagnostic and do not
lower the rating.
Real-time factor alone can make a deliberately heavy graph look informative
while hiding jitter that actually causes dropouts. This report helps users
evaluate both practical buffer stability and local native-boundary overhead. It does
not open an audio device and is not a substitute for the repeatable Criterion
regression suite. The bundled gain workload measures realistic hosting overhead,
not the algorithmic cost of arbitrary third-party synthesis, convolution, or
oversampling plug-ins.

Criterion writes an HTML index under each bench crate's `target/criterion`
directory (`dsp-core`, `dsp-render`, `dsp-resample`, `dsp-runtime`, `dsp-node`,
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
indexers, and other sustained workloads. Run the quick suite once before saving
a baseline so compilation and basic fixture generation are already warm.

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

IPC latency and throughput answer different questions. Small inline payloads
show request-routing overhead. Cold shared latency includes lazy region
creation and handle transfer. Warm sequential throughput is an effective
request/reply number and must not be presented as the channel's saturated
bandwidth. The 1/4/8/16 in-flight cases measure saturated duplex behavior and
response routing; telemetry reads represent the 30 Hz meter/transport polling
path. Shared-memory results still include the intentional one copy in each
direction at the native-addon/Node Buffer boundary.

The Windows reference release targets are 750 MiB/s for warm sequential 4 MiB
duplex, 1.5 GiB/s at eight in-flight, and p99 inline RTT at or below 1 ms.
During saturation, priority heartbeat p99 must remain at or below 500 ms and
the audio callback generation must continue advancing. Always report arena
offers and MessagePack body bytes with bandwidth: a 4 MiB attachment request
whose body is no longer below 8 KiB indicates a regression back into payload
serialization.

At 48 kHz the engine must still sustain at least 48,000 rendered frames per
second; at 96 kHz it must sustain at least 96,000. Divide frame throughput by
sample rate to estimate real-time factor, but treat it as supporting context.

Criterion measures timing distributions, while the allocation integration test
enforces a separate invariant: after warm-up, mixer processing, in-memory
rendering, preview command consumption, and recording tap capture must not
allocate or free memory on the calling thread.
