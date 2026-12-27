# Development Environment

This document describes the runtime and command-execution conventions for the
Heron development environment.

## Runtime Management

This project uses `mise` to manage the development tools required by the
JavaScript and Rust workspaces:

- APM
- Node.js
- pnpm
- Rust, including Cargo
- CMake 4.3 for native desktop packaging and the pinned VST3 SDK test fixtures

The requested versions and version policies are defined in the repository-root
`mise.toml`. `mise.lock` resolves those policies to concrete tool versions and
download artifacts so development and automation remain reproducible across
machines.

Install the locked toolchain with:

```sh
mise install
```

JavaScript dependencies are locked separately by `pnpm-lock.yaml`. Install them
with:

```sh
mise run install
```

The default desktop tasks use NSH 0.8. Cargo runs `nsh-bundler` to compile
`crates/native-desktop/ui/App.tsx` and embeds the result in the executable.
Rerun `mise run dev` after editing the view.

| Command                         | Result                                                                          |
| ------------------------------- | ------------------------------------------------------------------------------- |
| `mise run dev`                  | Stage locked plug-ins, build the probes and start the native desktop.           |
| `mise run build`                | Build the release desktop and probes and stage the plug-ins.                    |
| `mise run pack`                 | Install an unpacked app under `release/native/unpacked`.                        |
| `mise run package`              | Write a Windows NSIS installer, Linux tarball or macOS DMG to `release/native`. |
| `mise run check:native-ui`      | Generate Rust component declarations and type-check the NSH view.               |
| `mise run test:native-desktop`  | Run the Rust workspace tests. This is an alias for `mise run rust:test`.        |
| `mise run test:plugin-analysis` | Measure the bundled Gain VST3 with the desktop analysis engine.                 |
| `mise run test:builtin-vst3`    | Run Gain analysis and exercise Studio, Live, MIDI bindings and EQ.              |
| `mise run test:vst3-fixtures`   | Build and process the Steinberg AGain and NoteExpressionSynth examples.         |

The built-in and analysis tasks prepare the pinned bundles. The fixture task
uses the Steinberg SDK examples directly. On a Windows desktop with a GPU,
run `mise run test:windows-eq-editor` to verify hosted EQ resizing, pointer
gestures and zoom. The device playback test requires a separate
[hardware run](benchmarks.md#studio-import-and-multitrack-playback).

For the Linux AppImage use `mise run package:native-desktop:appimage`.
For a universal macOS DMG use `mise run package:native-desktop:universal`.
Linux needs GTK 4.14 or later, ALSA development headers and the X11/XCB
development packages listed in the setup-build action. Windows packaging
requires NSIS.

After changing TSX or the Rust component API, run `mise run check:native-ui`.
The task installs the locked workspace dependencies and runs the ignored
`emit_ui_types` test to generate `crates/native-desktop/ui/target/heron.d.ts`.
It then runs the NSH 0.8.0 CLI through `mise x` with the workspace TypeScript
compiler (`tsc.cmd` on Windows). Oxlint checks the view after these declarations
exist, separately from the JS-only lint job. No global CLI installation is needed.
`mise run check` includes this task. CI runs it once on Linux x64.

Website, script and packaging tasks depend on `install` when they need
workspace packages. Rust-only tasks such as `check-fast` and the
`rust:*` task family do not install pnpm dependencies. Their TypeScript helpers
run directly with the locked Node.js 26 runtime and use only built-in modules.

Windows native builds always include cpal's ASIO backend. Windows development
hosts therefore require Visual Studio's Desktop development with C++ workload
and the LLVM/Clang toolchain pinned by `mise.toml`. The LLVM release artifact is
installed from its versioned URL, avoiding
GitHub API release discovery. Set `LIBCLANG_PATH` to the installed toolchain's
`bin` directory containing `libclang.dll`. `asio-sys` downloads the Steinberg
ASIO SDK automatically; set `CPAL_ASIO_DIR` only when using a preinstalled SDK.
Runtime ASIO validation also requires a 64-bit vendor ASIO driver or a fallback
such as ASIO4ALL.

Offline Rubber Band resampling (`heron-rubberband-sys`) compiles C++ from the
vendored library and needs a working C++ toolchain on every platform (MSVC on
Windows, Apple Clang on macOS, `g++` on Linux). Linux CI installs `g++`
explicitly. The sys crate prefers `g++` on Linux when `CXX` is unset so hosts
whose default `c++` is a header-light Clang still build.

For a local SDK installation, set `CPAL_ASIO_DIR` in the repository-root
`.mise.local.toml` (ignored by Git):

```toml
[env]
CPAL_ASIO_DIR = 'C:/SDKs/ASIOSDK'
```

Use the SDK root containing `common/asio.h` and `host/asiodrivers.h`. Run
`mise trust .mise.local.toml` and confirm it appears in `mise config ls`.
Keep machine-specific paths in this local file rather than `mise.toml`.

The Cargo dev profile builds `libflac-sys` with optimization and debug symbols,
which selects CMake `RelWithDebInfo`. CMake `Debug` selects the debug MSVC CRT
(`/MDd`, `MSVCRTD`) for FLAC, conflicting with Rust's release CRT (`/MD`) and
causing LNK4098 in audio-host tests. Keep this package
override for dev and test builds; do not suppress the conflict with
`/NODEFAULTLIB:MSVCRTD`. After changing the profile, Cargo rebuilds the affected
dependency automatically.

The production VST3 probe and host are Rust binaries. CMake and the C++ workload
also build Steinberg SDK fixtures such as AGain and
NoteExpressionSynth from the recursive `third_party/vst3sdk` submodule.

## Running Commands

Always run project commands from a login shell so its normal startup files
activate `mise` and the repository-managed toolchain. On Windows, use
PowerShell 7 (`pwsh`), not Windows PowerShell 5.1 (`powershell.exe`). Run
repository tasks directly:

```sh
mise run dev
mise run check
mise run check-fast
mise run build
mise run format
mise run format-check
mise run lint
mise run test
mise run rust:test
mise run check:native-ui
mise run pack
mise run package
mise run docs
mise run docs-build
```

AI agents, automation, IDE subprocesses, and other non-interactive command
runners must also use a login environment rather than bypassing normal shell
startup. Verify the selected repository-managed tools directly:

```sh
rustc --version
cargo --version
node --version
pnpm --version
apm --version
mise run check
```

This prevents a system-global Node.js, pnpm, Rust, Cargo, or APM installation
from silently replacing the versions declared by the repository.

Agent skills declared in `apm.yml` are installed under `.agents/skills/` and
checked into git for fresh checkouts. Keep regenerating them with
`apm install --frozen` when dependencies change; leave `apm_modules/`
git-ignored as the local package cache.

mise owns repository task dependencies and shared prerequisites. Use the
`rust:*` mise tasks for Rust workspace work and root mise tasks whenever
JavaScript, Rust or packaging steps must be composed. pnpm scripts are
JavaScript ecosystem leaf tasks; Cargo owns crate dependencies and incremental
compilation. TypeScript scripts handle host-target discovery, native artifact
staging, and the coverage subprocess environment without compiling a Rust task
driver first. Keep task dependencies in mise rather than recreating a scheduler
inside those scripts.

Run hand-authored TypeScript scripts directly as `node scripts/<name>.ts`.
Use erasable TypeScript syntax and check it with the existing
`tsconfig.config.json` through `pnpm check:configs`; Node's type stripping does
not perform type checking.

Prefer the root `mise run check` task before handing off a completed change
because it is the repository's full validation path.

Use `mise run check-fast` for quick Rust formatting, Clippy and library
checks during editing. Run the full task for the host view and integration
tests.

`scripts/cargo-host.ts` discovers `rustc -vV`'s host triple through
`scripts/rust-target.ts` and passes an explicit `--target` to Cargo, preserving
build output under `target/<host-triple>/<profile>`. `scripts/native-build.ts`
stages the desktop and VST3 and CLAP probes. `plugins:prepare` downloads the
version-locked producer release into `target/bundles`. Universal macOS
packaging builds both Apple target triples and merges binaries with `lipo`.
See [built-in plug-in distribution](builtin-plugin-distribution.md).

VST3 SDK bindings are generated into Cargo's `OUT_DIR` by
`heron-vst3-host-sys/build.rs` and are not checked into Git. A clean build
therefore requires the pinned LLVM/Clang toolchain, including on non-Windows
hosts. Cargo reruns Bindgen when the wrapper or its VST3/ARA header inputs
change.

The VST3 Bindgen dependency enables only logging and runtime Clang loading;
generated bindings are formatted with the repository-managed rustfmt. Its
optional prettyplease formatter is disabled because independent resolution of
Bindgen's and prettyplease's `syn` major versions can break compilation during
lockfile updates, as in [PR #180](https://github.com/minori-live/heron/pull/180).

## Dependency Versions

As a general rule, use stable dependency and runtime releases. Avoid
prerelease, nightly, canary, or unpublished versions unless a specific task
requires one and the tradeoff has been discussed.

`mise.toml` may express a release line, such as Node.js 26 or Rust 1.98, while
`mise.lock` records the concrete resolved patch release. Do not hand-edit
`mise.lock`. After changing a tool declaration in `mise.toml`, or when
intentionally refreshing a resolved runtime, run:

```sh
mise lock
mise install
```

Commit the resulting `mise.lock` update together with the `mise.toml` change so
the runtime policy and its resolution stay synchronized.

The repository-root `VERSION` file is the source of truth for product
versions. Keep the Cargo workspace and versioned JavaScript manifests in
sync. Check the version before creating a release tag.

JavaScript dependency versions belong in the applicable `package.json`, with
resolved dependency changes committed in `pnpm-lock.yaml`. Use the
repository-managed pnpm rather than another package manager.

## Native macOS release

On a macOS release host, `mise run package:native-desktop:universal-signed`
builds both architectures and signs the bundled plug-ins, probes, diagnostics
companion and app with hardened runtime. It notarizes and staples the app before
creating, signing and notarizing the DMG in `release/native`. Use the release
certificate in `MAC_CSC_LINK` with `MAC_CSC_KEY_PASSWORD` and the App Store
Connect key in `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID` and `APPLE_API_ISSUER`.
A configured local signing identity in `CSC_NAME` and a notarytool keychain
profile in `HERON_NOTARY_PROFILE` are also supported.

## Coupled toolchain dependencies

Use the locked TypeScript compiler for the NSH view and tooling. Keep
`windows-core` compatible with `windows` because COM derive expansions use
its traits. Keep generated VST3 binding formatting on rustfmt as described
above. Validate process cleanup and tool resolution when changing pnpm.
