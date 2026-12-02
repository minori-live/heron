import { createHash } from "node:crypto"
import { createReadStream } from "node:fs"
import { lstat, mkdir, writeFile } from "node:fs/promises"
import { join } from "node:path"
import { releaseBuild } from "../src/shared/release-build.ts"

const suffixes = {
  "windows-x64": "Windows-AMD64.exe",
  "macos-universal": "Darwin-universal.dmg",
  "linux-x64": "x86_64.AppImage",
  "linux-arm64": "aarch64.AppImage"
} as const

export async function prepareNativeUpdate(
  directory: string,
  output: string,
  version: string,
  env: Record<string, string | undefined>
) {
  const release = releaseBuild(version, env)
  if (!release) throw new Error("Native update feeds require a validated release tag")
  const assets: Record<string, { name: string; size: number; sha256: string }> = {}
  for (const [platform, suffix] of Object.entries(suffixes)) {
    const name = `Heron-Native-${version}-${suffix}`
    const path = join(directory, name)
    const info = await lstat(path)
    if (!info.isFile() || info.size === 0) throw new Error(`Missing native installer: ${name}`)
    const hash = createHash("sha256")
    const contents: AsyncIterable<Buffer> = createReadStream(path)
    for await (const data of contents) hash.update(data)
    assets[platform] = { name, size: info.size, sha256: hash.digest("hex") }
  }
  await mkdir(join(output, "native"), { recursive: true })
  await writeFile(
    join(output, "native", `${release.channel}.json`),
    JSON.stringify({ schemaVersion: 1, version, assets }, null, 2) + "\n"
  )
}
if (import.meta.main) {
  const [assets, output, version] = process.argv.slice(2)
  if (!assets || !output || !version)
    throw new Error("Expected native assets, staged feed directory and version")
  await prepareNativeUpdate(assets, output, version, process.env)
}
