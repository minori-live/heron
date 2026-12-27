# Homebrew distribution

Heron builds the signed universal macOS DMG. The repository's manifest
promotion generates the native Cask, and
[the Homebrew tap](https://github.com/minori-live/homebrew-tap) owns review and
distribution through the public tap. Treat those as separate release checks.

## Release flow

1. Push the matching v-prefixed tag. The [release workflow](ci.md#creating-a-release)
   validates the version, signs and notarizes macOS and stages the update feed.
2. Publish the reviewed GitHub Release. For a newer stable release, manifest
   promotion writes `current/native/Casks/heron-native.rb` alongside the
   channel JSON in the same commit. Pages serves the
   [generated Cask](https://heron.minori.live/updates/native/Casks/heron-native.rb).
3. `notify-homebrew-tap.yml` independently dispatches a tap notification for
   stable v-prefixed releases containing `*-Darwin-universal.dmg`. Check the
   tap's actual Cask and PR before recommending a tap installation.

The generated Cask installs `Heron Native.app`. Validate the exact asset name,
version and SHA-256 against the release. The application requires macOS 14.2
or later. Drafts and prereleases do not advance the stable Cask.

## Setup and recovery

Configure `TAP_SYNC_TOKEN` in both repositories with a fine-grained PAT whose
resource owner is minori-live, whose only selected repository is homebrew-tap,
and whose permissions are Contents write and Pull requests write. Heron uses it
only to dispatch the Tap workflow. No custom GitHub App is needed.

Merge the Tap workflow onto its default branch, configure required checks and
auto-merge, and merge the notification workflow here before relying on automatic
updates. The initial Cask can use the existing Release. Full setup instructions
are owned by the Tap's
[maintenance guide](https://github.com/minori-live/homebrew-tap/blob/main/agents/docs/maintenance.md).

If notification fails, fix the reported credentials/configuration and run:

```sh
gh workflow run notify-homebrew-tap.yml --repo minori-live/heron --ref main
```

If notification succeeded but synchronization or PR checks failed, repair the
reported problem and run:

```sh
gh workflow run sync-heron.yml --repo minori-live/homebrew-tap --ref main
```

Both retries reconcile the latest stable Release without a tag input.
Notification failure does not unpublish the Release or block application update
manifests. The Tap preserves its previous Cask until successful synchronization
and merge. There is no scheduled compensation.

## Publication authority and validation

The published stable GitHub Release, not the development VERSION or dispatch
payload, selects the Cask version. Install the existing signed/notarized universal
DMG; the Tap does not rebuild Heron. Validate the API asset size/digest and required
assets before advancing the fixed PR. Synchronization does not need to download
the installer to obtain its SHA256. Reject drafts, prereleases, incomplete assets,
downgrades and same-version replacements. Failure leaves the previous Cask intact.

Heron owns builds, signing and notarization; Tap CI owns utility formatting/types
and Cask Ruby syntax. Installed upgrades and device behavior still require macOS
evidence. Publication has no atomic commit across repositories: notifications may
lag, credentials expire and manual dispatch reconciles the latest state. Renew
the scoped PAT and preserve required checks. Scheduled polling remains omitted.
