# Continuous integration and releases

The repository builds and publishes one Rust/NSH desktop. The workflows in
`.github/workflows/` own validation, packaging, draft releases and promotion.

## Workflows

- **CI** (`ci.yml`) runs on pull requests, pushes to `main`, nightly and on
  manual dispatch. It classifies the complete change and calls Test, Build
  and Nix. Configure the stable `Gate` job as the required PR check. After
  the gate succeeds on a push to `main`, the shared Pages workflow builds
  the website with the current update feed.
- **Test** (`test.yml`) runs `mise run ci:check:coverage` and
  `mise run test:builtin-vst3` on Linux x64, Windows x64 and macOS.
  The Linux Checks leg then runs
  `mise run check:native-ui` once against the registered Rust components.
  A separate Linux job runs `mise run test:js`, `mise run ci:check:static` and
  `mise run docs-build`. The Linux diagnostics job verifies consent and
  minidump delivery with `mise run test:native-diagnostics`.
  These jobs run independently. Keep performance measurements and timing
  thresholds out of CI.
- **Build** (`native-desktop.yml`) packages the desktop and its locked
  plug-ins. The full matrix produces a Windows x64 NSIS installer, Linux x64
  and arm64 AppImages and a universal macOS DMG. Each leg uploads
  `heron-native-installer-<platform>`. Direct manual runs also run
  `mise run test:native-desktop`. PRs and pushes to `main` set
  `CARGO_PROFILE_RELEASE_LTO=false` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`
  to shorten packaging runs. Tag builds retain release settings and stage
  [native symbols](crash-reporting.md#release-symbol-uploads).
- **Nix** (`nix.yml`) builds `.#heron` from source and runs the installed
  probes against bundled plug-ins on both Linux architectures and Apple Silicon.
  See [Nix distribution](nix-distribution.md) for validation details.
- **Publish** (`publish.yml`) validates the version tag, calls Test and Build,
  verifies all four native installers and stages the update manifest before
  creating a draft GitHub Release.
- **Publish update manifests** (`publish-updates.yml`) advances eligible
  channels after publication. Staging and promotion serialize writes to
  `update-manifests` through one concurrency group. Promotion calls `pages.yml`
  from `main`. Ordinary website deployments also copy `current/native` from
  that branch to `updates/native`. The [Homebrew tap](homebrew-distribution.md)
  receives a separate stable-release notification.

## Workflow tiers

- PRs and pushes to `main` run `Test`, `Build` and `Nix` by default.
  Eligible PRs pass `pr_smoke_build: true` to build
  only the Linux x64 AppImage. The full test and Nix matrices still run.
  Changes to workflows, setup actions, packaging scripts, native installer
  definitions, the NSH view bundle or its build configuration exercise the
  full installer matrix. `scripts/ci-docs-only.ts` defines the exact paths.
- Nightly CI validates `main` unless a completed full CI run on that exact SHA
  already passed. A documentation-only or skipped nightly run cannot qualify.
  Manual CI runs the full matrix. Manual and scheduled CI do not publish
  installers or deploy Pages.
- A `v*` tag runs [the release workflow](#creating-a-release) with all four
  packages and macOS signing enabled.

### Documentation-only changes

A documentation-only change skips the platform Checks, coverage finalization,
diagnostics, Build and Nix jobs. Every changed file must be an ordinary file
from this list.

- Root `README.md` and `AGENTS.md`.
- Markdown under `agents/docs/` and `docs/content/`.
- PNG, JPEG, GIF, WebP, and ICO images under `docs/content/public/`.

The Linux static and script checks still run. Successful `main` pushes still
deploy Pages after `Gate`.

The allowlist excludes CI/toolchain/APM files, installed agent skills, manifests,
lockfiles, install scripts, docs theme/configuration, and executable assets.
Executable files, symlinks, and submodules also require full CI even at an
allowlisted path. Renames check both the removed and added paths. PRs compare
their head with the merge base of the event's base and head revisions; main
pushes compare against a verified full-CI ancestor on `main`, so a docs push
cannot hide changes from cancelled or failed runs. A missing validated ancestor,
an empty diff, or a classification error falls back to full CI. Manual and tag
workflows retain their full default validation.
Classification uses the hosted runner's Node without installing a toolchain;
an unsupported runtime or missing output also defaults to full CI. The full
history checkout adds per-run overhead, which must be measured in hosted CI
before claiming net savings.

`Gate` requires successful classification and exact outcomes: all three suites
succeed for the full tier, only Build and Nix skip for the docs tier, and all
three skip for a verified duplicate nightly. Any unexpected failure,
cancellation, or skip fails the gate.

### Dependencies and coverage

The setup-build action installs the locked mise toolchain, platform libraries,
pinned VST3 and ARA SDKs and frozen pnpm dependencies. Windows includes ASIO.
Check jobs may restore the Cargo target directory. Packaging jobs restore
downloads separately to avoid reusing build-specific state.

`scripts/rust-coverage.ts` runs `cargo llvm-cov` on the Rust workspace in
`target-coverage` and normalizes paths in the LCOV report. The bundled VST3
checks run separately after coverage collection.
Each platform uploads `coverage/rust/lcov.info` to Codecov under its own Rust
flag. The final job triggers merged coverage notifications after the entire
Checks matrix succeeds. Pass `CODECOV_TOKEN` when available. Exercise plug-in
behavior with the pinned [built-in suite](builtin-plugin-distribution.md).

### Compiler cache writes

All Test and Build jobs use the same pinned sccache version and default GHA
namespace, allowing compatible compiler outputs to be reused across jobs and
artifacts. Do not partition this namespace by job or replace it with per-job
disk-cache archives. GitHub's branch visibility rules still apply: PR merge-ref
caches cannot warm main or another PR.

Main and tag runs use `SCCACHE_GHA_RW_MODE=READ_WRITE`; PRs and other branch
runs use `READ_ONLY`. This concentrates uploads on the shared producers and
avoids many concurrent PR jobs writing private copies of the same dependencies.
A PR cache miss still compiles normally, but that new output is not published
until a producer builds it. The tool version is pinned because changing sccache
also changes its GHA cache version and forces a cold cache. Setup also sets
`SCCACHE_SKIP_CACHE_CHECK=1` so a GHA rate-limit response cannot block server
startup, and probes `sccache --start-server` before enabling `RUSTC_WRAPPER`.
If the shared backend still fails to start, the job falls back to a runner-local
disk cache for that job only; tests and packaging still run.

The September 2026 audit found explicit cache rate-limit warnings in main's
mise/pnpm cache saves alongside hundreds of sccache write errors. GitHub limits
uploads to [200 cache entries per minute per repository](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching).
Concentrating writes reduces this pressure; a cold main matrix can still hit
the limit. This is not proof that every earlier sccache error was a rate limit.
Each job now reports hits, misses, writes, read/write errors, and recognized
service-error signatures through `mise run ci:report:sccache`. Raw service logs
are kept on the runner because they can contain authenticated URLs. Cache I/O
errors emit a warning without changing test or packaging results.

Validate on the next main run and subsequent PR: main should populate the
shared cache with fewer write errors, and PRs should reuse those entries with
zero writes. Compare total job time as well as cache statistics. If main still
reports errors, use the diagnostic category to distinguish rate limiting,
authorization, entry conflicts, and storage limits before making further changes.

### Universal macOS build ownership

`package:native-desktop:universal` runs `scripts/native-build.ts` to build
and merge both architectures with `lipo`, then
packages the app with CMake and CPack. The signed variant
`package:native-desktop:universal-signed` uses `scripts/package-native-macos.ts`
for signing, notarization and DMG creation.

## Creating a release

Keep `VERSION`, the Cargo workspace and JavaScript manifests in sync.
Verify [release channels and installation behavior](application-updates.md)
before pushing the tag.

```sh
mise run version:sync
mise run version:check
git tag "v$(cat VERSION)"
git push origin "v$(cat VERSION)"
```

The tag must equal `v` followed by the exact contents of `VERSION`.
A prerelease version such as `0.2.0-beta.1` creates a GitHub prerelease.
The publisher generates release notes and attests assets for public
repositories. Rerunning Publish can update an existing draft. It refuses to
overwrite a published release.

The tagged macOS job signs and notarizes the universal app and DMG. Configure
`MAC_CSC_LINK`, `MAC_CSC_KEY_PASSWORD`, `APPLE_API_KEY_P8`,
`APPLE_API_KEY_ID` and `APPLE_API_ISSUER` on the release host. The private key
is a Base64-encoded `.p8` file. Keep signing credentials out of PRs. Direct
manual packaging can request signing but does not enable the tag-only updater.
See [macOS release setup](environment.md#native-macos-release).

Check the draft installers, feed, signing and debug files before publication.
Validate installed upgrades on the target operating systems. The presence of
an artifact alone cannot establish device behavior or upgrade success.
