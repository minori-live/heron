# Plugin Analysis performance measurements

Plugin Analysis produces the complete report on each run. Switching the visible
analysis page does not change the native workload. Compare identical settings,
plug-in bytes, toolchain, and Cargo profiles; do not compare a debug baseline
with a release optimization.

## Reproduction

Use the locked toolchain from a login shell. On Windows use PowerShell 7, keep
ASIO enabled, and provide the LLVM and ASIO SDK paths described in
[Development environment](environment.md). A short temporary `CARGO_TARGET_DIR`
avoids Windows CMake path-length failures.

Run the ignored native diagnostic locally in an optimized build.

```sh
cargo test --locked --release -p heron-audio-host profile_analysis -- --ignored --nocapture --test-threads=1
```

`HERON_ANALYSIS_PROFILE_RUNS` selects the number of runs per configuration
(default four). The test covers a 16K order-5 sweep and a 64K order-7 random
excitation. Report cold and warm samples separately and retain workload sizes.
Keep plug-in preparation, audio processing, numerical work and drawing separate
when timing an end-to-end UI action.

## Interpretation

Processing speed deliberately paces captured audio for `realtime`, `x2`, and
`x4`. The full report includes 72 settled harmonic captures and 202 dynamics
level points at the defaults. Faster mathematical analysis cannot remove this
requested audio duration. `ultra` isolates processing and analysis overhead.

The built-in Gain chain exercises real plug-in loading, cloning, parameter
handling, and serial hosting. It does not predict the cost of a third-party
compressor, convolution reverb, or large instrument. Plug-in CPU performance
fields time warmed processing calls; they do not represent whole-report latency.

## Focused changes

The native model fit now reuses its FFT scratch, spectrum, and solver-product
buffers within one fit. It retains the original accumulation order, double
precision, transient exclusion, regularization, convergence threshold, and
iteration limit. A direct finite-convolution oracle checks the causal operator
and its adjoint, including padding and reuse after different inputs.

Coherent harmonic captures now use one double-precision FFT at their original
capture length for all measured orders. The previous implementation performed a
separate trigonometric integration over the same samples for each order. There
is no padding, window change, sample reduction, or shorter settling interval.
Tests cover weak harmonics, odd and non-power-of-two lengths, high bins near
Nyquist, clipping, L/R and Mid/Side routing, silence after reuse, and the existing
amplitude floor and unavailable-order rules. Distortion, response, dynamics,
oscilloscope, cancellation checkpoints, progress reporting, and plug-in lifecycle
remain unchanged.

## Native computation results

Measured on Windows 11 (10.0.26200), AMD Ryzen 9 5950X, with the locked Rust
1.99.0 toolchain, release optimization, and the Windows MSVC target with ASIO.
Saved baseline/candidate test executables ran in B/A then A/B order with no
concurrent builds or other task profiling. Each invocation completed four runs
of each mode: 32 complete jobs, six warm samples per version and mode. These
empty-chain measurements isolate Heron's computation from plug-in processing.

| Mode / stage                        | Before warm median | After warm median |
| ----------------------------------- | ------------------ | ----------------- |
| Sweep 16K/order 5, complete report  | 831.26 ms          | 435.57 ms         |
| Sweep model fit                     | 542.04 ms          | 229.54 ms         |
| Sweep harmonics                     | 128.10 ms          | 39.44 ms          |
| Random 64K/order 7, complete report | 1885.07 ms         | 1061.27 ms        |
| Random model fit                    | 755.99 ms          | 329.65 ms         |
| Random harmonics                    | 516.54 ms          | 147.04 ms         |

Complete-report warm ranges were 767.36–908.55 / 392.83–582.96 ms for sweep and
1744.15–2087.76 / 1011.09–1139.69 ms for random, before / after. Median elapsed
time fell by 47.6% and 43.7% respectively; these are local diagnostic results,
not confidence intervals or a performance guarantee. Other report stages were
not optimized, and their timing variation is not attributed to these changes.

The two first-process sweep runs were 968.78 and 863.55 ms before, and 594.83
and 396.67 ms after. The first random run in each process was 1889.11 and
2026.14 ms before, and 1037.24 and 1118.08 ms after; random followed sweep in
the same process, so these are not cold-process random measurements. Neither
measurement flushes the OS cache or represents application startup.

Every sweep run retained 408 capture calls and 8,408,152 frames. Every random
run retained 416 calls and 16,783,488 frames. Reusing solver buffers accounts
for the largest reduction; exact-length harmonic FFTs remove repeated
trigonometric work without reducing the requested measurements.

When comparing implementations, compare retained values, unavailable-value
masks, capture counts and workload dimensions separately from CPU timings.
Check weak harmonics and bins near Nyquist with analytic reference signals.
Close to the amplitude floor a small absolute error can produce a much larger
logarithmic difference.
