# Plugin Analysis

Plugin Analysis runs in an auxiliary NSH window with two volatile experiment
chains and reports independent of the open project and audio device. See
[performance notes](plugin-analysis-performance.md) for local diagnostics.

## Sessions, instances and jobs

The host owns the session and each effect locator. The native worker loads
independent instances for a measurement. Keep controller and editor work on
the platform UI thread. Run allocation, FFTs, fitting and timing aggregation
outside device callbacks.
Cancellation occurs between blocks; third-party calls are non-preemptible.

Invalidate work when the experiment changes. Publish a complete report only
for the matching request. Keep experiment state separate from document history.

Measure chain A, chain B and actual sample-wise A−B sequentially under the same
excitation. Difference retains phase and latency differences; it is neither a
dB subtraction nor automatically aligned. Publish the entire batch at one commit
after worker termination, release and endpoint cleanup. Edits invalidate the
batch; cancellation also stops remaining groups and repetition. Preparation
failure retains previous reports. Unknown cleanup quarantines remaining endpoints.

Retain worker-owned endpoints until the corresponding job settles. Request
cancellation on window close and release instances while the UI thread can
still service native callbacks. Quarantine an instance if cleanup is uncertain.
An unrecoverable third-party failure can terminate the desktop.

## Measurements

Floating-point excitation accepts −60 to +12 dBFS peak relative to amplitude 1.
Values beyond ±1 are preserved without clipping, normalization, integer conversion
or hardware output. Settings include tone frequency from 20 Hz to 0.45 sample rate,
polynomial order 3–7, L/R or M/S routing, excitation, FFT quality and pacing.
M/S folds M=(L+R)/2 and S=(L−R)/2 through the existing worker.

Linear analysis offers exponential-sweep deconvolution, calibrated delta and
deterministic white noise. They are different experiments for nonlinear or
time-varying effects. FFT sizes are bounded to 16384, 32768 or 65536; spectrogram
FFTs use one quarter. Worker pacing is 1x/2x/4x/unlimited independently of plug-in
processing mode, with cancellation checked during waits every 2 ms.
Default sweep duration is 1 s with 0.25 s settling/tail, adjustable for long memory.

Sweep analysis measures four stereo paths independently. Fundamental IR extraction
preserves its band-limited pre-zero lobe and removes excitation/reference-window
response. Display IR buckets retain signed peaks; delay uses original samples.
Remove delay before phase unwrap and restore it afterward; omit phase below −100 dB.
Silent RMS, repeated-sweep differences and truncated tails flag limitations.

Settled coherent sines measure H2–H8 relative to the measured fundamental. Orders
at/above Nyquist are unavailable, not zero; THD sums available orders. Distortion
adds single-tone THD/THD+N and fixed 60 Hz/7 kHz two-tone IMD. Oscilloscopes capture
sine, square, saw and triangle. Dynamics bounds ramp levels/step/time and three
envelope levels/durations; consecutive ramp levels retain processor history.

Harmonics 2D shows measured output spectrograms: time, frequency and Hann-windowed
dBFS magnitude. Exponential and linear sweeps are independently captured;
exponential output reuses the linear-response measurement. Peak-pooled grids are
bounded to 192 × 512 per channel/sweep; cancellation is checked between FFT
windows. They include non-harmonic/alias energy, not reconstructed H2–H8 curves.

The current parallel Hammerstein model gives each normalized input power its own
512-tap causal FIR plus fitted DC offset. Bounded regularized conjugate-gradient
regression uses FFT convolution/adjoint. Independent validation and cross-channel
checks are mandatory. DC gains form the static projection; actual FIRs form order
curves. Over 10% validation error or cross response above −40 dB relative to the
direct path marks independent-channel models unsuitable. Coupling, modulation,
dynamics or longer memory can exceed this approximation without a plug-in defect.
The earlier single-FIR strict Hammerstein model is historical.

CPU metrics time warmed callbacks at five supported block sizes against their
deadlines, excluding FFT, fitting and pacing. RSS deltas describe process
memory. Workspace estimates are separate. Neither measures exact third-party
allocations. Rust owns settings and reports. Validate identities, duplicates
and cardinality before running comparisons.

## Coordinates and presentation

Oscilloscope points carry positive `sample_stride` in original samples; point i
is at `i * sample_stride / sample_rate`. Input/output share stride and origin.
`delay_samples` remains original-sample units and duration covers the full capture.
Waveshaping linearly interpolates fractional delayed output and omits positions
outside overlap. Never derive stride from nominal duration or round delay to a
retained-point index. Each report uses its own rate/stride/delay.

All axes name units. Minimum grid steps are 1 Hz, 1 dB/dBc/dBFS, 1°, 0.01%,
0.01 FS, 0.01 ms, 0.001 s, 0.1 μs and 1 sample. Shared UI keeps at least eight
minimum steps on x and six on y across automatic, explicit and gesture domains.
Log frequency does not pan below 1 Hz; phase auto-range starts at −3° to +3°.
Linear ticks use rounded intervals and precision matching their steps. Display
limits do not round or alter measurement data.

Give the plot a readout and a single phase/progress state. Report actionable
errors and unavailable effects. Presentation changes such as channel, sweep
and color selection use the retained report. Keep resizing, hit testing and
drawing in the native view. Spectrogram hover reads the original FFT time,
frequency band and peak.

Analysis reports remain volatile. Disk/CLI loading, report export/persistence,
external hardware and an analyzer plug-in are outside current scope. Portable
EQ Fit export is separate; see [EQ integration](heron-eq.md#eq-fit-window-and-computation).

## Native desktop

Open **Spectrum analysis** from Studio or Live. Choose the effects for each
chain and start a measurement. Empty chains pass the signal through. The
difference mode subtracts the two paths sample by sample. The Rust worker
runs the configured sweep and diagnostic signals with independent instances
of each effect at its default state. Closing the window cancels its measurement.

The native spectrum view peak-pools each measured time-frequency grid and
switches between sweeps and channels from the retained report. The other views
show transfer response, distortion, dynamics, waveform, model and processing
timing. **EQ Fit** fits a selected response, overlays the fitted curve and saves
a Heron EQ v1 JSON preset. These windows keep their results in memory.
