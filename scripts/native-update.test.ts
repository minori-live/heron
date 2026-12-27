/// <reference types="node" />
import assert from "node:assert/strict"
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import test, { type TestContext } from "node:test"
import { prepareNativeUpdate } from "./prepare-native-update.ts"
import { promoteUpdateManifests } from "./promote-update-manifests.ts"

const installers = {
  "windows-x64": "Windows-AMD64.exe",
  "macos-universal": "Darwin-universal.dmg",
  "linux-x64": "x86_64.AppImage",
  "linux-arm64": "aarch64.AppImage"
}
const sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"

async function fixture(context: TestContext) {
  const root = await mkdtemp(join(tmpdir(), "heron-feed-"))
  context.after(() => rm(root, { recursive: true, force: true }))
  const current = join(root, "current", "native")
  const read = (channel: string) => readFile(join(current, `${channel}.json`), "utf8")
  const stage = async (version: string) => {
    const directory = join(root, "assets", version)
    const output = join(root, "versions", `v${version}`)
    const env = {
      HERON_RELEASE_BUILD: "true",
      GITHUB_REF: `refs/tags/v${version}`,
      GITHUB_EVENT_NAME: "push"
    }
    await mkdir(directory, { recursive: true })
    for (const suffix of Object.values(installers)) {
      await writeFile(join(directory, `Heron-Native-${version}-${suffix}`), "abc")
    }
    const prepare = () => prepareNativeUpdate(directory, output, version, env)
    await prepare()
    return { directory, output, prepare, env }
  }
  const promote = (version: string) => promoteUpdateManifests(root, `v${version}`)
  return { current, stage, read, promote }
}

await test("a stable release publishes all platforms and pins its macOS installer in the Cask", async (t) => {
  const { current, stage, read, promote } = await fixture(t)
  await stage("1.0.0")
  await promote("1.0.0")
  const contents = await read("latest")
  assert.deepEqual(JSON.parse(contents), {
    schemaVersion: 1,
    version: "1.0.0",
    assets: Object.fromEntries(
      Object.entries(installers).map(([platform, suffix]) => [
        platform,
        { name: `Heron-Native-1.0.0-${suffix}`, size: 3, sha256 }
      ])
    )
  })
  await stage("0.9.9")
  await promote("0.9.9")
  for (const channel of ["latest", "alpha", "beta", "rc"]) {
    assert.equal(await read(channel), contents)
  }
  const cask = await readFile(join(current, "Casks", "heron-native.rb"), "utf8")
  assert.ok(cask.includes('version "1.0.0"'))
  assert.ok(cask.includes(`sha256 "${sha256}"`))
  assert.ok(cask.includes("Heron-Native-#{version}-Darwin-universal.dmg"))
})

await test("beta reaches alpha users, rc stays isolated and no prerelease creates a stable Cask", async (t) => {
  const { current, stage, read, promote } = await fixture(t)
  for (const version of ["1.1.0-beta.10", "1.1.0-beta.2", "1.1.0-rc.1"]) {
    await stage(version)
    await promote(version)
  }
  assert.deepEqual((await readdir(current)).sort(), ["alpha.json", "beta.json", "rc.json"])
  assert.equal(await read("alpha"), await read("beta"))
  assert.ok((await read("beta")).includes('"1.1.0-beta.10"'))
  assert.ok((await read("rc")).includes('"1.1.0-rc.1"'))
})

await test("the release gate rejects mismatched tag pushes, extra files and empty installers", async (t) => {
  const { stage } = await fixture(t)
  const { directory, prepare, env } = await stage("1.0.0")
  env.GITHUB_REF = "refs/tags/v1.0.1"
  await assert.rejects(prepare())
  env.GITHUB_REF = "refs/tags/v1.0.0"
  const extra = join(directory, "debug.zip")
  await writeFile(extra, "x")
  await assert.rejects(prepare())
  await rm(extra)
  await writeFile(join(directory, "Heron-Native-1.0.0-Windows-AMD64.exe"), "")
  await assert.rejects(prepare())
})

await test("an invalid staged checksum cannot replace a published native feed", async (t) => {
  const { stage, promote, read } = await fixture(t)
  await stage("1.0.0")
  await promote("1.0.0")
  const initial = await read("latest")
  const { output } = await stage("1.1.0")
  const path = join(output, "native", "latest.json")
  await writeFile(path, (await readFile(path, "utf8")).replace(sha256, "bad"))
  await assert.rejects(promote("1.1.0"))
  assert.equal(await read("latest"), initial)
})
