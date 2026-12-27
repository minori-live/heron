# Crash reporting operations

This document owns current reporting operations, consent authority and limits.
The public DSN in `crates/native-desktop/src/diagnostics.rs` is separate from
the credentials used to upload debug files. See
[runtime authority and consent](#runtime-authority-and-consent).

## Native desktop

Heron Native starts with reporting disabled in its own application profile.
The **Crash reporting** preference in either workspace takes effect on the next
tagged release launch. Disabling commits a new consent epoch, revokes Crashpad
consent and closes the SDK immediately. Each epoch has a separate crash cache.
Only the process holding the diagnostics profile lock may change consent or
start the SDK. Development builds use a separate marked profile.

The packaged desktop loads its Sentry Native companion before the audio host.
The Rust build and package must both carry the version-matched release marker
and run outside a development or test environment. The companion reports native
process crashes. Minidumps include stack memory and can contain paths and other
sensitive material. Heron supplies the application version, disables sessions
and tracing, and attaches no project or audio files.

`mise run test:native-diagnostics` builds the pinned SDK and an isolated test
companion, then crashes two disposable child processes. The localhost ingest
server checks that revocation produces zero requests and a fresh consented crash
delivers a native minidump. Only the smoke build exports the test crash hook.
On Windows this test observed zero requests from the revoked process and one
Crashpad minidump from the consented process. Production ingestion and
server-side symbolication remain separate release checks.

`mise run native:stage-symbols` checks debug IDs for the desktop and both probe
executables against their Windows PDBs, macOS dSYMs or Linux ELF debug data.
Tagged CI retains these under `release/native-symbols/<version>/<target>`.
`mise run native:upload-symbols` uses the Sentry upload credentials described
below. The staged symbols and the deployed program must come from the same
build.

## Release symbol uploads

Configure the GitHub Actions repository secret `SENTRY_AUTH_TOKEN` with Sentry
release/artifact upload permissions, and repository variables `SENTRY_ORG` and
`SENTRY_PROJECT` for the destination organization/project ID or slug. The token is
only passed to the tagged-release build's symbol-upload step and never packaged.
Configure all three values together. Without them, the upload command stages
the files locally and logs that upload is unconfigured. Tagged CI retains
`heron-native-symbols-<platform>` artifacts. Keep matching symbols in the
release archive for as long as the release is supported.

A tagged build keeps full native debug information for the desktop and both
probe executables. Validate debug IDs, including both architectures for
universal macOS builds. Use `mise run native:stage-symbols` for local staging.
To upload a retained artifact with the configured Sentry CLI, extract it and
run `sentry-cli debug-files upload --include-sources --wait <directory>`.
Keep the [plug-in symbol policy](builtin-plugin-distribution.md#symbols)
separate from the application.

## Release validation

For production confirmation, install a tagged artifact, explicitly enable crash
reports, restart, reproduce the actual fault and relaunch. Check Sentry's release,
native attachment, architecture and symbolicated Heron frames. Do not deliberately
crash a session containing unsaved creative work.

## Runtime authority and consent

The Rust diagnostics owner starts the reporting companion only for eligible
packaged releases with explicit consent. Do not reuse a revoked epoch or send
old pending dumps after consent changes. Fail closed when consent is missing,
malformed or inaccessible. Isolate local test profiles and use a loopback
endpoint for deliberate crash tests. [ADR-0027](adr/0027-sentry-crash-reporting.md)
records historical rationale. Production intake and symbolication require
their own evidence.
