# Application updates

Main owns update state and installation admission. [ADR-0006](adr/0006-tagged-release-updates.md)
explains the distribution and explicit-install choice; [CI](ci.md) owns publishing.

## Eligibility and distribution

Only tag-push publishing sets `HERON_RELEASE_BUILD`, validates `vVERSION`, and
embeds version/channel in main. The installed application must match that
version. Development, ordinary CI and local packages never instantiate the
updater; Linux additionally requires the AppImage environment.

The locked electron-builder/electron-updater stack uses Windows NSIS, universal
macOS DMG plus update ZIP, and Linux x64/arm64 AppImages. macOS requires Developer
ID signing and notarization; Windows retains the unsigned packaging policy.
Supported versions are `X.Y.Z` and `X.Y.Z-alpha.N/beta.N/rc.N`. Stable excludes
prereleases; alpha may advance to beta/stable, beta to stable, and rc follows rc.
Downgrades are disabled after channel assignment.

The bundled generic provider reads `https://heron.minori.live/updates/`.
Manifests reference absolute public GitHub Release installer URLs; the renderer
cannot supply a feed or token. Generate with `--publish never` and validate
channel files, referenced sizes and metadata before uploading. Linux uses
separate `CHANNEL-linux.yml` and `CHANNEL-linux-arm64.yml`.

Stage versioned manifests on `update-manifests` before draft Release creation.
Release assets include installers and the macOS ZIP, excluding manifests and
blockmaps. Publication promotes staged manifests to `current/` and deploys them
with Pages. Ordinary docs deployments preserve that feed. Differential downloads
are disabled because blockmaps are not distributed. Never overwrite published
Releases; corrections use higher versions.

The historical 0.5.1 GitHub-provider build and earlier non-enabled packages need
one manual installation to enter the Pages feed; later Pages builds update
through it. A draft Release alone does not advance the feed.

## Scheduling and installation

Automatic checks start after startup and repeat every four hours. Checks and
downloads wait for 30 seconds without transport, recording or background activity;
failed activity lookup defers work. Playback starting later does not cancel a
download already in progress. Manual checks remain available. Disable both
`autoDownload` and `autoInstallOnAppQuit`.

Settings and the persistent ready notice subscribe to the same state. Only
**Restart and update** admits installation. Renderer runs normal save/discard/
cancel and project close. Main independently refuses open projects or active
audio, gates new mutations, drains admitted work and rechecks closure. Await
audio shutdown and strict worker exit before `quitAndInstall(false, true)`.
Ordinary quit must not inherit a cancelled installation intention.

## Receipts and recovery

Requests target the desktop-session resource, carrying expected revision and
idempotency key. Events carry epoch and monotonic revision. Admission commits the
start of work, not completed installation. The bounded session registry retains
1,024 receipts, replays duplicates without side effects and rejects excess unique
requests. Snapshot reads reconcile missed acknowledgements/events. This registry
has a different lifetime from project-command transfer receipts.

Public states/failures are typed and localized; raw updater errors remain main
logs. Check/download failures are retryable. Unconfirmed shutdown or installer
failure quarantines updating until relaunch; failed preparation never starts the
installer. Once native shutdown starts, mutations stay blocked and ordinary quit
remains available. If an admitted document open wins before shutdown, release
the gate so that document can be saved. The updater owns download caching and
verification; installation replaces application files, not project data.

Installed N-to-N+1 upgrades on Windows, signed macOS and both Linux architectures
must cover offline checks, interrupted downloads and cancelled saves. Unit tests
cannot establish installed upgrade behavior; release evidence remains separate.

## Native desktop packages

The Rust/NSH client uses a separate feed under
`https://heron.minori.live/updates/native/CHANNEL.json`. To include native
installers in a tagged release, set the repository Actions variable
`HERON_PUBLISH_NATIVE=true` before pushing the tag. The default release
continues to publish the Electron installers and their existing manifests.
The native publisher requires all four native installers, including a signed
and notarized universal macOS DMG. Users can install these artifacts manually
or receive them through an explicitly published Electron transition release.
Nix users update through the pinned flake. Local builds and workflow-dispatch
packages omit the native update client.

The publisher streams each finished installer through SHA-256 and records its
byte length and filename. Native builds verify the tag against Cargo and
`VERSION` at compile time. The client selects the current platform, checks the
version and channel, and constructs the expected GitHub Release URL itself.
Staging and promotion use the existing `versions/vVERSION` and `current`
directories with a `native/` child. A stable release advances all compatible
native channels, and an older tag leaves newer entries in place.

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

### Migrating installed Electron releases

Before pushing the transition tag, set both repository Actions variables
`HERON_ELECTRON_NATIVE_MIGRATION=true` and `HERON_PUBLISH_NATIVE=true`.
The tag workflow rejects a migration without native publishing. It builds a
normal Electron installer with a migration marker embedded in main and stages
the four native installers and their channel JSON alongside the ordinary
Electron YAML. Publish the draft and let the manifest promotion workflow
finish. Earlier installed Electron versions first receive the marked release
through their usual channel. Its existing update settings and banner then
offer **Install Heron Native**.

The transition release uses the native feed for its installed channel. It can
offer the same version for the change of host, or a newer compatible release.
Both clients reject downgrades. Once on the native host, the same tag produces
no further offer. Without the migration marker a packaged Electron installation
continues using its regular updater, including the macOS update ZIP. Removing
the variable affects future Electron builds. An already installed transition
build retains its marker.

Electron main uses its existing idle, close/save, mutation-drain and audio
shutdown checks. The N-API adapter and native desktop use the same Rust library
to select the platform artifact, stream and verify its length and SHA-256, and
verify it again at handoff. Windows opens the NSIS installer for the separate
`Heron Native` installation directory. macOS opens the notarized DMG containing
the separate native application bundle. Cancelling either installer leaves
the Electron application available. On Linux, the transition preserves the
old Electron executable as `<name>.<version>.electron.previous.AppImage`
beside the original launch path. The next native upgrade can keep its own
`<name>.<version>.previous.AppImage` there too. A failed exec restores the
previous executable. Installing does not convert any project file. The old
application and its corresponding documents can be reopened independently.

Release acceptance requires the published Electron YAML, native JSON and all
four assets, a real installed pre-transition version and a transition build.
Check the old version's update into the transition, cancel a project save, then
confirm installation and open the new host. Verify Gatekeeper acceptance of the
signed and notarized macOS DMG and app, Windows NSIS install/cancel, and the
AppImage backup and relaunch on Linux x64 and arm64. Windows currently uses
the project's unsigned installer policy. Tests with a loopback server and
staged artifacts do not exercise those published installation chains.

Run `cargo test --locked -p heron-native-updater` for the offline,
interrupted, cancelled, digest, channel and failed-launch cases. The test uses
a loopback HTTP fixture and temporary files. The release metadata tests in
`apps/desktop/src/main/updates/update-assets.test.ts` also cover opt-in
promotion. Installed upgrades, code signing, Gatekeeper acceptance and native
release publication still require their respective release-host checks.

On its first packaged release launch, Heron Native reads the existing
Electron `Heron/settings.json` profile. It copies the locale, explicit audio
worker limits, and absolute swap directory into its own profile. Studio and
Live recovery files use a separate `heron-native` directory on the chosen
disk. An existing native snapshot takes precedence on subsequent launches.
The transition Electron build also stages the last successfully started
device, backend and buffer size in `native-audio-preferences.json`. A first
native installation directly from an older Electron build needs its devices
selected once. Native device and language changes take precedence afterward.
The importer leaves the old configuration in place and native crash reporting
requires a new consent choice. Electron-specific preferences remain available
to the prior installation.
