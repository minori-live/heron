# Nix distribution

The root flake builds the Rust/NSH application from the selected source
revision for Linux x64 and arm64 and for Apple Silicon and Intel macOS.

## Package contract

`nix run .#heron` and the default app both launch `bin/heron`.
`nix/package.nix` builds the desktop, VST3 probe and CLAP probe with
`Cargo.lock`. Cargo embeds the TSX view with `nsh-bundler`. CMake installs
the native bundle and its platform resources. The flake's NixOS, nix-darwin
and home-manager modules select this package through `programs.heron`.

`nix/native-inputs.nix` selects the matching locked runtime archive
(`linux-x64`, `linux-arm64` or `macos-universal`) from
`heron-plugins.lock.json`. Verify the archive digest and check its manifest
against the platform, release version and source commit. Install the private
VST3 inventory with the application.

- Linux installs the bundle inventory under `share/heron-native/plugins` and
  includes desktop and MIME associations.
- macOS installs `Applications/Heron Native.app` and a command-line wrapper.
  Plug-ins live inside `Contents/Resources/plugins`. Preserve their signatures.

The package leaves system plug-in directories untouched. See
[built-in distribution](builtin-plugin-distribution.md) for the artifact contract.

## Revisions and releases

`nix run github:minori-live/heron` builds the selected default-branch revision.
Use `github:minori-live/heron/vX.Y.Z` for a release tag or an exact commit to
select a particular source revision. NixOS, nix-darwin, and home-manager
consumers record that revision in their own flake lockfiles.

The tagged Publish workflow continues to validate, test, and build installers,
stage update manifests, and create a draft GitHub Release. Nix packaging does
not write back application hashes, move the version tag, or update `main`.
Homebrew Tap notification and update-manifest promotion remain separate steps
after the Release is published.

## Updating dependencies

Update the VST3 and ARA revision and hash pairs in
[`nix/sources.nix`](../../nix/sources.nix) when those SDKs change.
Cargo dependencies use checksums from `Cargo.lock`. Built-in plug-in hashes are
not stored there: `pnpm plugins:update` writes Nix SRI digests into
`heron-plugins.lock.json`, and the package derivation reads them from that lock.
Bump `nixpkgs-intel-darwin` on its own when the Intel toolchain should move;
it does not follow `nixpkgs`. Validate both Linux architectures and the native
macOS build after any of these input changes. `x86_64-darwin` is evaluated in
CI; compiling it needs an Intel Mac or another `x86_64-darwin` builder.

## Validation

The CI workflow checks formatting, runs `nix flake check`, builds `.#heron`
and exercises the installed probes. Linux x64 also evaluates both Darwin
derivations. The smoke test checks the app, manifest and file associations,
then requires each bundled VST3 to process stereo audio and exit successfully.
The package checks run the document, storage, container and updater tests.

```sh
nix fmt -- --check flake.nix nix/*.nix
nix flake check --print-build-logs
nix build .#heron --print-build-logs --out-link result-heron
```

Run the platform smoke test with `jq` and GNU coreutils available. On Linux
use an X server, for example
`xvfb-run --auto-servernum bash nix/smoke.sh ./result-heron linux-x64`.
Use `linux-arm64` for ARM Linux and `bash nix/smoke.sh ./result-heron macos-universal`
on macOS. Confirm the desktop and device workflow separately on target hardware.
