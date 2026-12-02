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
- CMake 4.3 for building the pinned VST3 SDK test fixtures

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

Run `mise run dev` to stage the locked built-in VST3s and launch the native
desktop. `mise run dev:electron` launches the Electron development watchers. Linux needs GTK
4.14 or later, ALSA development headers and the X11/XCB development packages
listed in the setup-build action. The Windows build uses the same ASIO SDK as
the embedded Electron audio host. Package Windows with
`mise run package:native-desktop`, Linux with
`mise run package:native-desktop:appimage`, and macOS with
`mise run package:native-desktop:universal`. The output directory is
`release/native`.

JavaScript, N-API, Electron, and documentation tasks depend on `install` when
they need workspace packages. Rust-only tasks such as `check-fast` and the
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
causing LNK4098 in audio-host tests and the native addon. Keep this package
override for dev and test builds; do not suppress the conflict with
`/NODEFAULTLIB:MSVCRTD`. After changing the profile, Cargo rebuilds the affected
dependency automatically.

The production VST3 probe and host are Rust binaries. CMake and the C++ workload
are only required when building Steinberg SDK fixtures such as AGain and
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
mise run coverage
```

Other repository tasks include:

```sh
mise run pack
mise run native
mise run bench:quick
mise run version:check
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

Use pnpm workspace filters for package-level commands:

```sh
pnpm --filter @heron/desktop test:unit
pnpm --filter @heron/project-db test:integration
pnpm --filter @heron/dsp-node build
pnpm format:check
pnpm lint
mise run rust:test
```

mise owns repository task dependencies and shared prerequisites. Use the
`rust:*` mise tasks for Rust workspace work and root mise tasks whenever
JavaScript, Rust, N-API, or packaging steps must be composed. pnpm scripts are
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

`mise run check-fast` is the edit-loop path: Rust formatting, workspace lib/bin
Clippy, and library tests. It deliberately skips NAPI builds, integration tests,
examples, and benchmark compilation; `mise run check` remains the merge gate.

`scripts/cargo-host.ts` discovers `rustc -vV`'s host triple through
`scripts/rust-target.ts` and passes an explicit `--target` to Cargo, preserving
build output under `target/<host-triple>/<profile>`. The `native:*` mise tasks
combine the package-local `@heron/dsp-node` napi-rs build with VST3 and CLAP
probe builds and `plugins:prepare`. `scripts/native-build.ts` stages the probes
into `target/debug` or `target/release`; the preparation task downloads the
version-locked producer release into `target/bundles`. The macOS universal CI
task builds both Apple target triples and uses the same native-build script to
merge the probes with `lipo`, then verifies the downloaded universal plug-ins
before Electron packaging. See
[built-in plug-in distribution](builtin-plugin-distribution.md).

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

`mise run check`, `mise run lint`, and the platform-native CI task build debug
N-API bindings before type-aware Oxlint, residual Vue ESLint, package
TypeScript checks, and tests that resolve `@heron/dsp-node`, so the gitignored
loaders and typings exist in CI and clean checkouts.

Within `check:static`, formatting and script/configuration type checks have no
native-build prerequisite. Checks that resolve native declarations depend on
their generation explicitly. Cargo tasks sharing the normal target directory
use mise's `wait_for` ordering when scheduled together, without making a
standalone `rust:*` task install JavaScript dependencies or build the addon.

Oxfmt formats the tracked TypeScript, JavaScript, Vue, JSON, YAML, Markdown,
and CSS sources. Oxlint performs the primary type-aware TypeScript and Vue
script checks, while residual ESLint covers Vue templates and typed Vue
scripts. `eslint-plugin-oxlint` disables native rule overlap without disabling
the typed rules that Oxlint cannot yet execute inside Vue SFCs. Keep `oxlint`
and `eslint-plugin-oxlint` on matching versions when updating this toolchain.

rustfmt and Clippy cover every Rust workspace crate. Generated napi-rs loaders
and typings (gitignored under the native addon crates), Drizzle migration
metadata, lockfiles, build output, and third-party sources are excluded from
the JavaScript formatting and linting paths.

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

Product version is lockstep across the monorepo. The repository-root `VERSION`
file is the single source of truth; `mise run version:sync` copies it into root
`Cargo.toml` (`[workspace.package].version`) and every versioned workspace
`package.json`, then rebuilds the N-API bindings. That rebuild regenerates the
gitignored JavaScript loaders and typings
(`crates/*/index.js`, `crates/*/index.d.ts`) from each package manifest, so
those files are never committed. `mise run version:check` (part of
`mise run check`) fails if any mirrored manifest version drifts. Do not edit
those mirrored version fields by hand.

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

Dependency manifests, catalogs and locks own exact versions. Plain `tsc` consumers
use the `@typescript/native` alias; programmatic compiler API consumers, Vue
checking and typed ESLint use the `typescript` compatibility alias. Declare the
native compiler in each workspace invoking it directly. Do not replace type checks
with transpilation to bypass API incompatibility.

Application/shared tests use the default Vitest catalog; Storybook's Vitest and
Playwright provider stay together in the named `storybook` catalog while its
stable addon requires the older family. Move them together when compatibility is
established. Keep `windows-core` compatible with `windows` because COM derive
expansions use its traits. The minimatch 3 override retains a callable CommonJS
brace-expansion export. Renovate's scoped constraints protect these edges.

Earlier dependency records described a temporary Bindgen/syn/prettyplease lock
repair. The current configuration instead disables prettyplease and uses rustfmt,
as described above. Preserve process cleanup when updating pnpm: the historical
12.6 child-process-group behavior could leave Storybook pipes open after tests
finished. Current versions remain in mise and workspace locks, not this prose.
