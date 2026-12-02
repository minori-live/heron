import { access, mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import assert from "node:assert/strict"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { afterEach, describe, expect, it, vi } from "vitest"
import type { ProjectGraphSnapshot } from "@heron/contracts"
import { AssetMaterializer } from "./asset-materializer"

const graph: ProjectGraphSnapshot = {
  sampleRate: 48_000,
  tracks: [],
  channels: [],
  audioClips: [
    {
      id: "clip-1",
      assetId: "asset/one",
      trackId: "track-1",
      name: "Take",
      startFrame: 0,
      sourceOffsetFrames: 0,
      sourceLengthFrames: Number.MAX_SAFE_INTEGER,
      fadeInFrames: 0,
      fadeOutFrames: 0,
      lengthFrames: 10,
      assetSampleRate: 48_000,
      assetChannels: 1
    },
    {
      id: "clip-2",
      assetId: "asset/one",
      trackId: "track-1",
      name: "Take 2",
      startFrame: 10,
      sourceOffsetFrames: 0,
      sourceLengthFrames: Number.MAX_SAFE_INTEGER,
      fadeInFrames: 0,
      fadeOutFrames: 0,
      lengthFrames: 10,
      assetSampleRate: 48_000,
      assetChannels: 1
    }
  ],
  sends: [],
  plugins: [],
  midiClips: [],
  tempoMap: {
    ticksPerQuarter: 960,
    tempoEvents: [{ tick: 0, beatsPerMinute: 120 }],
    timeSignatureEvents: [{ tick: 0, numerator: 4, denominator: 4 }]
  },
  keySignatureEvents: []
}

describe("AssetMaterializer", () => {
  let userData: string

  afterEach(async () => {
    if (userData) await rm(userData, { recursive: true, force: true })
  })

  it("materializes unique assets into the mixer cache", async () => {
    userData = await mkdtemp(join(tmpdir(), "asset-materializer-"))
    const source = {
      assetContentHashes: vi.fn(async () => [{ id: "asset/one", contentHash: "hash1" }]),
      readAssetAudio: vi.fn(async () => new Uint8Array([1, 2, 3, 4]))
    }
    const materializer = new AssetMaterializer(userData, source)

    const paths = await materializer.materialize(graph, source)

    expect(source.assetContentHashes).toHaveBeenCalledWith(["asset/one"])
    expect(source.readAssetAudio).toHaveBeenCalledOnce()
    const path = paths.get("asset/one")
    assert(typeof path === "string")
    expect(path).toMatch(/asset_one-hash1\.bwf$/)
    await expect(readFile(path)).resolves.toEqual(Buffer.from([1, 2, 3, 4]))
  })

  it("reuses an already materialized cache file", async () => {
    userData = await mkdtemp(join(tmpdir(), "asset-materializer-"))
    const source = {
      assetContentHashes: vi.fn(async () => [{ id: "asset/one", contentHash: "hash1" }]),
      readAssetAudio: vi.fn(async () => new Uint8Array([9]))
    }
    const materializer = new AssetMaterializer(userData, source)

    const [first, second] = await Promise.all([
      materializer.materialize(graph, source),
      materializer.materialize(graph, source)
    ])

    expect(first.get("asset/one")).toBe(second.get("asset/one"))
    expect(source.readAssetAudio).toHaveBeenCalledOnce()
    const path = first.get("asset/one")
    assert(typeof path === "string")
    await expect(access(path)).resolves.toBeUndefined()
  })

  it("falls back to an unknown hash when the content hash is missing", async () => {
    userData = await mkdtemp(join(tmpdir(), "asset-materializer-"))
    const source = {
      assetContentHashes: vi.fn(async () => []),
      readAssetAudio: vi.fn(async () => new Uint8Array([7]))
    }
    const materializer = new AssetMaterializer(userData, source)

    const paths = await materializer.materialize(graph, source)

    expect(paths.get("asset/one")).toMatch(/asset_one-unknown\.bwf$/)
  })

  it("reuses imported bytes only while the persisted content hash matches", async () => {
    userData = await mkdtemp(join(tmpdir(), "asset-materializer-"))
    const stagedPath = join(userData, "converted.bwf")
    await writeFile(stagedPath, new Uint8Array([1, 2, 3]))
    const source = {
      assetContentHashes: vi.fn(async () => [{ id: "asset/one", contentHash: "hash1" }]),
      readAssetAudio: vi.fn(async () => new Uint8Array([9, 8, 7]))
    }
    const materializer = new AssetMaterializer(userData, source)

    await materializer.adoptImportedAsset({ id: "asset/one", contentHash: "hash1" }, stagedPath)
    const importedPath = await materializer.materializeAsset("asset/one")
    assert(typeof importedPath === "string")
    await expect(readFile(importedPath)).resolves.toEqual(Buffer.from([1, 2, 3]))
    await expect(access(stagedPath)).rejects.toMatchObject({ code: "ENOENT" })
    expect(source.readAssetAudio).not.toHaveBeenCalled()

    source.assetContentHashes.mockResolvedValue([{ id: "asset/one", contentHash: "hash2" }])
    const updatedPath = await materializer.materializeAsset("asset/one")
    assert(typeof updatedPath === "string")
    expect(updatedPath).not.toBe(importedPath)
    await expect(readFile(updatedPath)).resolves.toEqual(Buffer.from([9, 8, 7]))
    expect(source.readAssetAudio).toHaveBeenCalledExactlyOnceWith("asset/one")
  })

  it("resolves a saved asset directly and refuses an incomplete generation", async () => {
    const id = "asset/one"
    const location = {
      path: "/music/set.hrs",
      media_range: { asset_id: id, offset: 2 ** 33, length: 8192 }
    }
    const locations = new Map([[id, location]])
    const source = { resolveAudioRanges: vi.fn(async () => locations) }
    const resolver = new AssetMaterializer("unused", source)
    expect((await resolver.materialize(graph)).get(id)).toEqual(location)
    expect(source.resolveAudioRanges).toHaveBeenCalledWith([id])
    locations.clear()
    await expect(resolver.materializeAsset(id)).rejects.toThrow("no project media range")
  })
})
