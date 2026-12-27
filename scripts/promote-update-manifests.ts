/// <reference types="node" />
import { mkdir, readFile, writeFile } from "node:fs/promises"
import { resolve } from "node:path"
import { nativeHomebrewCask } from "./native-homebrew-cask.ts"
import { maxAssetSize, parseReleaseVersion, suffixes } from "./prepare-native-update.ts"

const channels = {
  latest: ["latest", "alpha", "beta", "rc"],
  beta: ["alpha", "beta"],
  alpha: ["alpha"],
  rc: ["rc"]
} as const

function compareReleaseVersions(left: string, right: string): number {
  const a = parseReleaseVersion(left).order
  const b = parseReleaseVersion(right).order
  for (const index of [0, 1, 2, 3, 4] as const) {
    const difference = a[index] - b[index]
    if (difference !== 0) return difference
  }
  return 0
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
}

function manifestVersion(contents: string): string {
  const manifest: unknown = JSON.parse(contents)
  if (
    !isObject(manifest) ||
    Object.keys(manifest).length !== 3 ||
    manifest.schemaVersion !== 1 ||
    typeof manifest.version !== "string" ||
    !isObject(manifest.assets) ||
    Object.keys(manifest.assets).length !== Object.keys(suffixes).length
  ) {
    throw new Error("Invalid native update manifest")
  }
  for (const [platform, suffix] of Object.entries(suffixes)) {
    const asset = manifest.assets[platform]
    if (
      !isObject(asset) ||
      Object.keys(asset).length !== 3 ||
      asset.name !== `Heron-Native-${manifest.version}-${suffix}` ||
      typeof asset.size !== "number" ||
      !Number.isSafeInteger(asset.size) ||
      asset.size < 1 ||
      asset.size > maxAssetSize ||
      typeof asset.sha256 !== "string" ||
      !/^[a-f0-9]{64}$/.test(asset.sha256)
    ) {
      throw new Error(`Invalid update asset for ${platform}`)
    }
  }
  return manifest.version
}

export async function promoteUpdateManifests(directory: string, tag: string): Promise<void> {
  if (!tag.startsWith("v")) throw new Error(`Invalid release tag: ${tag}`)
  const version = tag.slice(1)
  const { channel } = parseReleaseVersion(version)
  const source = resolve(directory, "versions", tag, "native", `${channel}.json`)
  const contents = await readFile(source, "utf8")
  if (manifestVersion(contents) !== version) {
    throw new Error(`Staged manifest has the wrong version: ${source}`)
  }
  const current = resolve(directory, "current", "native")
  await mkdir(current, { recursive: true })
  for (const target of channels[channel]) {
    const destination = resolve(current, `${target}.json`)
    const existing = await readFile(destination, "utf8").catch((error: unknown) => {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") return null
      throw error
    })
    if (existing !== null && compareReleaseVersions(version, manifestVersion(existing)) <= 0)
      continue
    if (target === "latest") {
      const cask = nativeHomebrewCask(version, contents)
      await mkdir(resolve(current, "Casks"), { recursive: true })
      await writeFile(resolve(current, "Casks", "heron-native.rb"), cask)
    }
    await writeFile(destination, contents)
  }
}

if (import.meta.main) {
  const [directory, tag] = process.argv.slice(2)
  if (!directory || !tag) throw new Error("Expected manifest worktree and release tag")
  await promoteUpdateManifests(directory, tag)
}
