# Application preferences and onboarding

The native desktop owns user preferences. Keep these separate from project
settings, which belong to the document revision and undo history. Appearance,
language, onboarding and tutorial settings use NSH storage. Audio device and
diagnostics preferences have their own Rust owners.

## Commit and failure behavior

Validate settings before persistence. Keep a rejected change editable and
show a specific recovery action. Do not mark onboarding complete after a
failed write. A change to crash reporting must reflect durable consent.
[Crash reporting](crash-reporting.md) owns activation, revocation and cleanup.

## Welcome setup

The host reads `welcome-complete` on launch. Setup offers appearance,
language and a diagnostics choice. **Continue** saves completion without
enabling diagnostics. With consent, **Save and restart** records completion
and requests a restart. Keep the action disabled while a consent write is
busy or its state cannot be read. Saving consent alone sends no report.

Restart follows the same project close decisions as quitting. Stop admitting
new work and reconcile pending operations before teardown. Prevent duplicate
launches. Keep a blocked restart recoverable without reopening a partially
stopped runtime.

## Tutorials

Studio Basics opens when an arrangement becomes available, automatic tours
are enabled and the user has not seen the tour. NSH storage keeps
`studio-tour-auto` and `studio-tour-seen`. Closing the tour records it as
seen. Help can replay it without changing document contents or transport.
Leave the arrangement to dismiss transient steps.
