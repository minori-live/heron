# Heron EQ host integration and fitted-preset interchange

[Heron Plugins](https://github.com/minori-live/heron-plugins/blob/main/agents/docs/README.md)
owns the native EQ source, DSP, editor and their tests. Its
[EQ notes](https://github.com/minori-live/heron-plugins/blob/main/agents/docs/heron-eq.md)
maintain the feature, filter, preview-worker and editor acceptance contracts.
This document owns Heron's integration and fitting/export requirements.
[ADR-0031](adr/0031-artifact-delivered-built-in-plugins.md) explains the source and
release ownership choice. The [ADR index](adr/README.md#2026-10-12-consolidation)
links the original EQ records for historical rationale.

## Ownership

Heron owns:

- The native magnitude fitter in `crates/native-desktop/src/analysis/fit.rs`
  and portable preset export.
- The built-in catalog, actual VST3 capability probe, embedded audio host,
  parameter gestures and opaque project-state persistence.
- Prepared-bundle response/automation tests, native hosted editor resize and
  lifecycle tests and native fitting, export and cancellation acceptance.
- Numerical and historical compatibility fixtures under
  `crates/audio-host/tests/fixtures/eq-fit/`.

The producer owns `crates/plugin-dsp/src/eq/`, `plugins/heron-eq/`, shared Iced
widgets and pinned toolkit patches. Heron prepares released VST3 bundles as
described in [built-in distribution](builtin-plugin-distribution.md); it has no
plugin source dependency. Plugin runtime/UI tests belong to the producer.

## Fitted-preset contract

The Rust fitter and native Zero Latency processor use the same digital RBJ
Bell/LowShelf/HighShelf convention: one section per fitted band, unchanged
frequency/gain/Q and an independent output gain. Stored `slope_db_oct: 12`
selects the single-section configuration; it is not a Bell's asymptotic roll-off.
`fit-preset.json` and `fit-response.json` in Heron's fixture directory retain
the 48 kHz numerical contract. The producer's corresponding fixtures live in
`plugins/heron-eq/tests/fixtures/`; they are separately owned compatibility
copies. Preserve their provenance rather than regenerate expected responses
from the current implementation.

Portable exports use
`{ "format": "heron-eq", "version": 1, "config": EqConfig }` with static bands
and no dynamic-processing fields. They are distinct from opaque VST3
component/controller state chunks. Heron currently has no full portable-preset
importer. To apply a fit, copy the exported JSON into an empty Zero Latency EQ
instance using Tools → Paste bands, then set output gain to Overall Gain.
Pasting appends bands and preserves destination globals. A flat, zero-band fit
needs only the output gain setting.

The fitter's quota is an upper bound, not an exact count or optimality
certificate. Its default remains three bands and search remains cancellable.
The plug-in’s sidechain Match function has a separate
bounded slot policy. Fit exports describe magnitude filters at the selected
sample rate. They cannot reconstruct phase, delay, nonlinearities or the source
plugin's channel routing.

## Host and project compatibility

Heron EQ retains processor class `live.minori.heron.eq` and canonical Windows
VST3 class ID `8A8341D5CA36B6C9A9572788F40EBB9F`. Heron's runtime confirms actual
mono, mono-to-stereo and stereo layouts, stereo sidechain, event buses and editor
support through the prepared bundle. Category or manifest metadata alone does
not prove MIDI capability or audio behavior.

Heron saves and restores opaque VST3 processor and controller state with
the project. Keep plug-in state fixtures separate from portable presets.

The packaged EQ test measures seven sine responses in all three host channel
modes against the fitting fixture. Its output automation test proves causality
at a 32-sample boundary. The locked Truce wrapper coalesces host automation into
sub-blocks of at least 32 samples; MIDI event offsets do not establish
one-sample precision for arbitrary host parameter automation.

Each hosted editor operates on one instance. Closure revokes its host bridge,
balances outstanding gestures and clears only its generation's solo ownership.
Heron's queued callback evidence does not establish behavior for external DAWs
that destroy an editor reentrantly inside a parameter callback. AU/other-DAW
acceptance belongs to the producer's release gates.

## Verification

Prepare the pinned built-ins, then run the host integration suite.

```sh
mise run plugins:prepare
cargo test --locked -p heron-audio-host --test builtin_eq_bundle -- --ignored --test-threads=1
```

Check fitted values against the independent fixture, then exercise EQ Fit
selection, cancellation, Chinese labels and JSON export through the native
window. The plug-in's editor and the analysis window have distinct lifetimes
and focus behavior. See the producer's
[EQ verification notes](https://github.com/minori-live/heron-plugins/blob/main/agents/docs/heron-eq.md).

## EQ Fit window and computation

Use a measured magnitude path from the current analysis report. Resolve the
selection from the retained report and pass immutable frequencies, magnitude,
sample rate and settings to the Rust fitter. Keep fitting and export separate
from the project and any active plug-in instance.

Reject results for a replaced target or measurement. Cancel pending work on
replacement or disposal. Preserve the measurement on failure so users can
correct an invalid selection or retry. Fit publication is the commit point.
Export writes a portable preset and leaves the active graph unchanged.

Quota is 1–24 sections, default three, with independent overall gain outside it.
Bounded multi-start nonlinear least squares chooses Bell/LowShelf/HighShelf types
and finite frequency/gain/Q bounds. Evaluate digital RBJ response at the report's
sample rate and original bins; reject invalid/unstable candidates. All three use
`alpha = sin(2*pi*f/Fs)/(2*Q)`. Shelf Q is damping, not a universal shelf-slope
setting. Fit measured magnitude, not inverse correction or smoothed plot pixels.

Reject malformed/insufficient input, unusable floors and clearly unreliable
measurements; surface weaker diagnostics as warnings. No per-bin confidence mask
exists, so a successful fit cannot certify measurement confidence. Accept/reject
the whole input rather than silently dropping bins. Equal-weight raw-bin residual
is measured minus fitted dB; display RMS, maximum absolute residual, elapsed time
and the bounded gain-only baseline (mean measured dB clamped to gain limits).
The current report has 384 log-frequency samples per path; inter-bin narrow
features remain unresolved. Search is reproducible for an identical input but
makes no global optimum claim. It models neither phase/delay/nonlinearity nor a
stereo transfer matrix. A cross-path fit cannot create routing in an ordinary EQ.

## Producer compatibility boundary

The producer owns current DSP, native UI, preview/preparation workers, telemetry
and toolkit patches. Heron does not carry a second copy of that specification.
Preserve 24 stable parameter slots and separate processing order: deleting a band
cannot renumber automation. Presence differs from bypass. Retired dynamic offsets
and Character global ID 6 remain reserved; static IDs and saved state retain their
meaning. Host multichannel support is not implied by stereo M/S controls.

Portable v1 static presets reject nonfinite values, duplicate/out-of-range IDs,
more than 24 bands and unsupported combinations before replacement. Explicit
output defaults apply; the retired top-level `character` field is ignored and
omitted on export, while other envelope validation remains strict. Legacy dynamic
fields cannot re-enable retired processing. Band paste failure preserves settings.
Heron has no live-instance directory or cross-editor bridge; clipboard transfers
explicit settings only. Host history/presets are not implemented by reintroducing
local native history or whole-preset controls.

Native Pre/Post and sidechain spectra must describe actual instance audio, never
a response curve substituted for measured Post. EQ Match uses the instance's
sidechain; other live instances are not reference/control targets. Host latency
must describe the active processor; pending/failed preparation keeps prior audio
until a valid replacement, with off-callback publication/retirement. The producer
owns detailed DSP/editor validation; Heron verifies retained state, automation,
latency, editor lifecycle and fitted-preset behavior at its integration boundary.
