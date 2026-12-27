/// <reference types="node" />
import assert from "node:assert/strict"
import test from "node:test"
import {
  downloadAssets,
  findFile
} from "../docs/.vitepress/theme/components/home/home-downloads.ts"

await test("desktop downloads select the native installer for the release version and platform", () => {
  const files = [
    "Heron-Native-1.0.0-Darwin-universal.dmg",
    "Heron-Native-1.0.0-Windows-AMD64.exe",
    "Heron-Native-1.0.0-x86_64.AppImage",
    "Heron-Native-1.0.0-aarch64.AppImage"
  ].map((name) => ({ name, url: name, size: 1 }))
  const release = { version: "1.0.0", publishedAt: new Date(0), files }
  const { macos, windows, linux } = downloadAssets.daw
  const assets = [...macos, ...windows, ...linux]
  assert.deepEqual(
    assets.map((asset) => findFile(release, asset)),
    files
  )
  for (const asset of assets) {
    assert.equal(findFile({ ...release, version: "1.0.1" }, asset), undefined)
  }
})
