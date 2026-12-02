#!/usr/bin/env bash
set -euo pipefail

package="$(realpath "${1:?usage: smoke.sh <package> <plugin-platform>}")"
platform="${2:?usage: smoke.sh <package> <plugin-platform>}"

if [[ -d "$package/Applications/Heron Native.app" ]]; then
  contents="$package/Applications/Heron Native.app/Contents"
  resources="$contents/Resources"
  probes="$contents/MacOS"
  test -x "$package/bin/heron-native-desktop"
  test -x "$probes/heron-native-desktop"
elif [[ -d "$package/share/heron-native" ]]; then
  resources="$package/share/heron-native"
  probes="$package/bin"
  test -x "$probes/heron-native-desktop"
  test -f "$package/share/applications/heron-native.desktop"
elif [[ -d "$package/Applications/Heron.app" ]]; then
  resources="$package/Applications/Heron.app/Contents/Resources"
  probes="$resources"
  test -x "$package/bin/heron"
  test -x "$package/Applications/Heron.app/Contents/MacOS/heron"
  test -f "$resources/app.asar"
else
  resources="$package/lib/heron/resources"
  probes="$resources"
  test -x "$package/bin/heron"
  test -f "$package/share/applications/heron.desktop"
  test -f "$resources/app.asar"
fi

manifest="$resources/plugins/bundle-manifest.json"
probe="$probes/heron-vst3-probe"
test -x "$probe"
test -x "$probes/heron-clap-probe"
jq -e --arg platform "$platform" '
  .schemaVersion == 1 and .platform == $platform and (.plugins | length >= 4)
' "$manifest"
plugins="$(jq -er '.plugins[] | [.bundleName, .nativeId, .kind] | @tsv' "$manifest")"

while IFS=$'\t' read -r bundle class_id kind; do
  case "$kind" in
    effect | instrument) ;;
    *) printf 'Unsupported plug-in kind: %s\n' "$kind" >&2; exit 1 ;;
  esac

  # Run the layout child directly: the discovery parent deliberately tolerates
  # teardown crashes after JSON is flushed. CI requires processing and exit 0.
  printf 'Processing stereo audio with %s\n' "$bundle"
  output="$(timeout --kill-after=5s 30s env \
    HERON_VST3_PROBE_CLASS="$class_id" \
    HERON_VST3_PROBE_LAYOUT="$kind:stereo" \
    "$probe" "$resources/plugins/$bundle")"
  printf '%s\n' "$output"
  jq -e '
    .supported == true and
    any(.buses[]; .direction == "output" and .kind == "main" and .channels == 2)
  ' <<< "$output"
done <<< "$plugins"

printf 'Installed built-in plug-ins processed audio and exited successfully.\n'
