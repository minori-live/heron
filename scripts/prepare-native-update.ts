/// <reference types="node" />
import { createHash } from "node:crypto"
import { createReadStream } from "node:fs"
import { lstat, mkdir, readdir, writeFile } from "node:fs/promises"
import { join } from "node:path"

export const suffixes = {
  "windows-x64": "Windows-AMD64.exe",
  "macos-universal": "Darwin-universal.dmg",
  "linux-x64": "x86_64.AppImage",
  "linux-arm64": "aarch64.AppImage"
} as const
export const maxAssetSize = 8 * 1024 ** 3

const channelOrder = { alpha: 0, beta: 1, rc: 2, latest: 3 } as const

export function parseReleaseVersion(version: string) {
  const match =
    /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(alpha|beta|rc)\.(0|[1-9]\d*))?$/.exec(version)
  if (!match) throw new Error(`Invalid release version: ${version}`)
  const channel = (match[4] ?? "latest") as keyof typeof channelOrder
  const order = [
    Number(match[1]),
    Number(match[2]),
    Number(match[3]),
    channelOrder[channel],
    Number(match[5] ?? 0)
  ] as const
  if (!order.every(Number.isSafeInteger)) throw new Error(`Invalid release version: ${version}`)
  return { channel, order }
}

export async function prepareNativeUpdate(
  directory: string,
  output: string,
  version: string,
  env: Record<string, string | undefined>
) {
  const { channel } = parseReleaseVersion(version)
  if (
    env.HERON_RELEASE_BUILD !== "true" ||
    env.GITHUB_REF !== `refs/tags/v${version}` ||
    env.GITHUB_EVENT_NAME !== "push"
  ) {
    throw new Error("Native update feeds require a validated release tag")
  }
  const names = await readdir(directory)
  if (names.length !== Object.keys(suffixes).length) {
    throw new Error("Expected exactly one native installer per supported platform")
  }
  const assets: Record<string, { name: string; size: number; sha256: string }> = {}
  for (const [platform, suffix] of Object.entries(suffixes)) {
    const name = `Heron-Native-${version}-${suffix}`
    if (!names.includes(name)) throw new Error(`Missing native installer: ${name}`)
    const path = join(directory, name)
    const info = await lstat(path)
    if (!info.isFile() || info.size === 0 || info.size > maxAssetSize)
      throw new Error(`Invalid native installer: ${name}`)
    const hash = createHash("sha256")
    const contents: AsyncIterable<Buffer> = createReadStream(path)
    for await (const data of contents) hash.update(data)
    assets[platform] = { name, size: info.size, sha256: hash.digest("hex") }
  }
  await mkdir(join(output, "native"), { recursive: true })
  await writeFile(
    join(output, "native", `${channel}.json`),
    JSON.stringify({ schemaVersion: 1, version, assets }, null, 2) + "\n"
  )
}
if (import.meta.main) {
  const [assets, output, version] = process.argv.slice(2)
  if (!assets || !output || !version)
    throw new Error("Expected native assets, staged feed directory and version")
  await prepareNativeUpdate(assets, output, version, process.env)
}
