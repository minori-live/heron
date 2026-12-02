export function nativeHomebrewCask(version: string, contents: string): string {
  const metadata = JSON.parse(contents) as {
    version?: unknown
    assets?: { "macos-universal"?: { name?: unknown; sha256?: unknown } }
  }
  const dmg = metadata.assets?.["macos-universal"]
  if (
    !/^\d+\.\d+\.\d+$/.test(version) ||
    metadata.version !== version ||
    dmg?.name !== `Heron-Native-${version}-Darwin-universal.dmg` ||
    typeof dmg.sha256 !== "string" ||
    !/^[a-f0-9]{64}$/.test(dmg.sha256)
  ) {
    throw new Error("A native Cask requires the stable universal macOS release asset")
  }
  return `cask "heron-native" do
  version "${version}"
  sha256 "${dmg.sha256}"

  url "https://github.com/minori-live/heron/releases/download/v#{version}/Heron-Native-#{version}-Darwin-universal.dmg"
  name "Heron Native"
  desc "Digital audio workstation"
  homepage "https://heron.minori.live/"

  auto_updates true
  depends_on macos: :sonoma

  app "Heron Native.app"

  caveats "Requires macOS 14.2 or later."
end
`
}
