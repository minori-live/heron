# Application updates

## Native desktop packages

The signed macOS universal DMG, Windows x64 NSIS installer and Linux x64 and
arm64 AppImages share a native release manifest. Tagged builds use the feed
at `https://heron.minori.live/updates/native/CHANNEL.json`. Development,
ordinary CI and local packages omit the updater. Nix users follow their pinned
source revision. Application updates never convert project formats.

[Publish](ci.md#creating-a-release) runs `scripts/prepare-native-update.ts`
after all four installers arrive. The staged manifest records the release
version, supported files and schema version. The release must be published
before `scripts/promote-update-manifests.ts` advances the current channels.

| Published version | Channels eligible to advance    |
| ----------------- | ------------------------------- |
| `X.Y.Z`           | `latest`, `alpha`, `beta`, `rc` |
| `X.Y.Z-alpha.N`   | `alpha`                         |
| `X.Y.Z-beta.N`    | `alpha`, `beta`                 |
| `X.Y.Z-rc.N`      | `rc`                            |

The publisher streams each finished installer through SHA-256 and records its
byte length and filename. Native builds verify the tag against Cargo and
`VERSION` at compile time. The client selects the current platform, checks the
version, channel and expected filename, and constructs the GitHub Release URL
itself. It requires HTTPS and checks each download against the manifest's byte
length and SHA-256. The manifest has no independent signature. The release
workflow signs and notarizes the macOS bundle and disk image and generates
build attestations for public repositories.

Staging and promotion use the existing `versions/vVERSION` and `current`
directories with a `native/` child. A stable release advances all compatible
native channels, and an older tag leaves newer entries in place.

## Installation and recovery

The workspace shows check, download progress, cancel and restart controls. A
transfer writes to a unique temporary file in the application data directory.
Only a complete file matching the declared size and digest becomes ready. A
failed transfer can be retried. Restart uses the Studio save, discard or keep
for recovery prompt. Stop audio, finish active work and close any Live show
first. After document close, Heron checks that the workspace is idle again and
requires the embedded audio worker to exit within 15 seconds. It rechecks the
installer digest immediately before handing it to the platform.

- Windows opens the verified per-version NSIS installer interactively.
- macOS opens the verified DMG. The user installs its signed bundle in Finder.
- Linux replaces the running AppImage at its existing path. Before switching,
  Heron preserves the previous executable as
  `<name>.<old-version>.previous.AppImage` beside it. A failed launch
  restores the previous file. The destination must support a writable
  directory and hard links.

## Release acceptance

Verify the published feed against all four artifacts. Check offline behavior,
interrupted downloads, cancelled saves, retries and N-to-N+1 installation from
a real packaged version. Verify signed and notarized macOS app and DMG
acceptance, Windows NSIS install and cancel, and AppImage backup and relaunch
on both Linux architectures. The Windows installer follows the project's
unsigned installer policy.

Run `cargo test --locked -p heron-native-updater` for the offline,
interrupted, cancelled, digest, channel and failed-launch cases. The test uses
a loopback HTTP fixture and temporary files. These checks do not establish
installed upgrades, signing, Gatekeeper acceptance or release publication.
