import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { afterEach, describe, expect, it } from "vitest"
import { verifyUpdateAssets } from "../../../scripts/verify-update-assets.ts"
import { prepareUpdateManifests } from "../../../scripts/prepare-update-manifests.ts"
import { prepareNativeUpdate } from "../../../scripts/prepare-native-update.ts"
import { promoteUpdateManifests } from "../../../scripts/promote-update-manifests.ts"
import { parse } from "yaml"

const directories: string[] = []
afterEach(async () => {
  for (const directory of directories.splice(0))
    await rm(directory, { recursive: true, force: true })
})

describe("release update assets", () => {
  it.each([
    null,
    [],
    "metadata",
    {},
    { version: "1.0.0", files: "files" },
    { version: "1.0.0", files: [] }
  ])("rejects malformed metadata: %j", async (metadata) => {
    const directory = await mkdtemp(join(tmpdir(), "heron-updates-"))
    directories.push(directory)
    await writeFile(join(directory, "latest.yml"), JSON.stringify(metadata))
    await expect(verifyUpdateAssets(directory, "1.0.0", "latest", "windows-x64")).rejects.toThrow(
      "Invalid update version/files"
    )
  })

  it.each([
    null,
    [],
    "file",
    {},
    { url: 42 },
    { url: "Heron.exe", sha512: 42, size: 1 },
    { url: "Heron.exe", sha512: "", size: 1 },
    { url: "Heron.exe", sha512: "hash", size: "1" },
    { url: "Heron.exe", sha512: "hash", size: -1 },
    { url: "Heron.exe", sha512: "hash", size: 1.5 },
    { url: "Heron.exe", sha512: "hash", size: Number.MAX_SAFE_INTEGER + 1 }
  ])("rejects malformed file entries before accessing artifacts: %j", async (file) => {
    const directory = await mkdtemp(join(tmpdir(), "heron-updates-"))
    directories.push(directory)
    await writeFile(
      join(directory, "latest.yml"),
      JSON.stringify({
        version: "1.0.0",
        files: [{ url: "Heron.exe", sha512: "hash", size: 1 }, file]
      })
    )
    await expect(verifyUpdateAssets(directory, "1.0.0", "latest", "windows-x64")).rejects.toThrow(
      "Invalid update files[1]"
    )
  })

  it.each([
    ["windows-x64", "latest.yml", "Heron.exe"],
    ["macos-universal", "latest-mac.yml", "Heron.zip"],
    ["linux-x64", "latest-linux.yml", "Heron-x64.AppImage"],
    ["linux-arm64", "latest-linux-arm64.yml", "Heron-arm64.AppImage"]
  ])("validates all metadata references for %s", async (platform, metadataName, artifact) => {
    const directory = await mkdtemp(join(tmpdir(), "heron-updates-"))
    directories.push(directory)
    const bytes = Buffer.from("test installer")
    const metadata = {
      version: "1.0.0",
      files: [
        {
          url: artifact,
          size: bytes.length,
          sha512: "electron-builder-generated-value"
        }
      ]
    }
    await writeFile(join(directory, artifact), bytes)
    // JSON is valid YAML; the fixture passes through the same production YAML parser.
    await writeFile(join(directory, metadataName), JSON.stringify(metadata))
    expect(await verifyUpdateAssets(directory, "1.0.0", "latest", platform)).toBe(metadataName)
    await writeFile(join(directory, artifact), "truncated")
    await expect(verifyUpdateAssets(directory, "1.0.0", "latest", platform)).rejects.toThrow()
  })
  it("points Pages manifests at Release installers without blockmap metadata", async () => {
    const directory = await mkdtemp(join(tmpdir(), "heron-updates-"))
    directories.push(directory)
    const output = join(directory, "pages")
    const bytes = Buffer.from("installer")
    for (const [name, artifact] of [
      ["beta.yml", "Heron.exe"],
      ["beta-mac.yml", "Heron.zip"],
      ["beta-linux.yml", "Heron-x64.AppImage"],
      ["beta-linux-arm64.yml", "Heron-arm64.AppImage"]
    ] as const) {
      await writeFile(join(directory, artifact), bytes)
      await writeFile(
        join(directory, name),
        JSON.stringify({
          version: "1.0.0-beta.1",
          files: [
            {
              url: artifact,
              size: bytes.length,
              sha512: "electron-builder-generated-value",
              blockMapSize: 123
            }
          ],
          path: artifact
        })
      )
    }
    await prepareUpdateManifests(directory, output, "1.0.0-beta.1", "beta")
    const manifest = parse(await readFile(join(output, "beta.yml"), "utf8"))
    expect(manifest.files).toEqual([
      {
        url: "https://github.com/minori-live/heron/releases/download/v1.0.0-beta.1/Heron.exe",
        size: bytes.length,
        sha512: "electron-builder-generated-value"
      }
    ])
    expect(manifest.path).toBe(manifest.files[0].url)
    for (const name of ["beta-mac.yml", "beta-linux.yml", "beta-linux-arm64.yml"])
      expect(parse(await readFile(join(output, name), "utf8")).files[0].url).toContain(
        "/releases/download/v1.0.0-beta.1/"
      )
  })
  it("promotes published versions without regressing a newer prerelease channel", async () => {
    const directory = await mkdtemp(join(tmpdir(), "heron-updates-"))
    directories.push(directory)
    for (const [tag, channel] of [
      ["v1.1.0-alpha.1", "alpha"],
      ["v1.1.0-beta.1", "beta"],
      ["v1.0.1", "latest"],
      ["v1.1.0", "latest"]
    ] as const) {
      const staged = join(directory, "versions", tag)
      await mkdir(staged, { recursive: true })
      for (const suffix of ["", "-mac", "-linux", "-linux-arm64"])
        await writeFile(join(staged, `${channel}${suffix}.yml`), `version: ${tag.slice(1)}\n`)
      if (tag !== "v1.0.1") {
        const version = tag.slice(1)
        for (const suffix of [
          "Windows-AMD64.exe",
          "Darwin-universal.dmg",
          "x86_64.AppImage",
          "aarch64.AppImage"
        ])
          await writeFile(join(staged, `Heron-Native-${version}-${suffix}`), "abc")
        await prepareNativeUpdate(staged, staged, version, {
          HERON_RELEASE_BUILD: "true",
          GITHUB_EVENT_NAME: "push",
          GITHUB_REF: `refs/tags/${tag}`
        })
      }
    }
    await promoteUpdateManifests(directory, "v1.1.0-alpha.1")
    await promoteUpdateManifests(directory, "v1.1.0-beta.1")
    await promoteUpdateManifests(directory, "v1.0.1")
    await expect(readFile(join(directory, "current/native/latest.json"))).rejects.toMatchObject({
      code: "ENOENT"
    })
    const nativeBeta = JSON.parse(
      await readFile(join(directory, "current/native/alpha.json"), "utf8")
    )
    expect(nativeBeta.version).toBe("1.1.0-beta.1")
    expect(nativeBeta.assets["windows-x64"]).toEqual({
      name: "Heron-Native-1.1.0-beta.1-Windows-AMD64.exe",
      size: 3,
      sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    })
    expect(Object.keys(nativeBeta.assets).sort()).toEqual([
      "linux-arm64",
      "linux-x64",
      "macos-universal",
      "windows-x64"
    ])
    expect(parse(await readFile(join(directory, "current/alpha.yml"), "utf8")).version).toBe(
      "1.1.0-beta.1"
    )
    expect(parse(await readFile(join(directory, "current/latest.yml"), "utf8")).version).toBe(
      "1.0.1"
    )
    await promoteUpdateManifests(directory, "v1.1.0")
    const cask = await readFile(join(directory, "current/native/Casks/heron-native.rb"), "utf8")
    expect(cask).toContain('cask "heron-native"')
    expect(cask).toContain('version "1.1.0"')
    expect(cask).toContain(`sha256 "${nativeBeta.assets["macos-universal"].sha256}"`)
    expect(cask).toContain('app "Heron Native.app"')
    await promoteUpdateManifests(directory, "v1.1.0-beta.1")
    for (const channel of ["latest", "alpha", "beta", "rc"]) {
      expect(parse(await readFile(join(directory, `current/${channel}.yml`), "utf8")).version).toBe(
        "1.1.0"
      )
      expect(
        JSON.parse(await readFile(join(directory, `current/native/${channel}.json`), "utf8"))
          .version
      ).toBe("1.1.0")
    }
  })
  it("does not accept metadata for a different architecture or version", async () => {
    const directory = await mkdtemp(join(tmpdir(), "heron-updates-"))
    directories.push(directory)
    await writeFile(
      join(directory, "beta-linux.yml"),
      JSON.stringify({ version: "0.9.0", files: [{}] })
    )
    await expect(
      verifyUpdateAssets(directory, "1.0.0-beta.1", "beta", "linux-arm64")
    ).rejects.toThrow()
    await expect(
      verifyUpdateAssets(directory, "1.0.0-beta.1", "beta", "linux-x64")
    ).rejects.toThrow("Invalid update version")
  })
})
