import { access, mkdir, rename, rm, writeFile } from "node:fs/promises"
import { randomUUID } from "node:crypto"
import { join } from "node:path"
import type { ProjectGraphSnapshot } from "@heron/contracts"
import type { AssetContentHash } from "@heron/project-db/protocol"
import type { AudioMediaLocation, NativeAssetLocation } from "../audio-host/wire/graph"
export type { NativeAssetLocation } from "../audio-host/wire/graph"

interface LargeObjectAssetReader {
  assetContentHashes(ids: string[]): Promise<AssetContentHash[]>
  readAssetAudio(assetId: string): Promise<Uint8Array>
}

export type ProjectAssetReader =
  | LargeObjectAssetReader
  | {
      resolveAudioRanges(ids: string[]): Promise<ReadonlyMap<string, NativeAssetLocation>>
    }

export class AssetMaterializer {
  private readonly cacheDirectory: string
  private readonly creating = new Map<string, Promise<void>>()

  constructor(
    userData: string,
    private readonly projects: ProjectAssetReader
  ) {
    this.cacheDirectory = join(userData, "mixer-cache")
  }

  /** Publish the already-persisted import without reading its large object back. */
  async adoptImportedAsset(asset: AssetContentHash, stagedPath: string): Promise<void> {
    await mkdir(this.cacheDirectory, { recursive: true })
    await rename(stagedPath, this.assetPath(asset.id, asset.contentHash))
  }

  private assetPath(id: string, contentHash: string): string {
    const safeId = id.replace(/[^a-zA-Z0-9_-]/g, "_")
    return join(this.cacheDirectory, `${safeId}-${contentHash}.bwf`)
  }

  async materialize(
    graph: ProjectGraphSnapshot,
    source: ProjectAssetReader = this.projects
  ): Promise<ReadonlyMap<string, AudioMediaLocation>> {
    const ids = [
      ...new Set([
        ...graph.audioClips.map((clip) => clip.assetId),
        ...graph.tracks.flatMap((track) => (track.freeze ? [track.freeze.assetId] : []))
      ])
    ]
    return this.materializeIds(ids, source)
  }

  async materializeAsset(
    assetId: string,
    source: ProjectAssetReader = this.projects
  ): Promise<AudioMediaLocation> {
    const paths = await this.materializeIds([assetId], source)
    const path = paths.get(assetId)
    if (!path) throw new Error(`Audio asset '${assetId}' could not be materialized`)
    return path
  }

  private async materializeIds(
    ids: readonly string[],
    source: ProjectAssetReader
  ): Promise<ReadonlyMap<string, AudioMediaLocation>> {
    if ("resolveAudioRanges" in source) {
      const locations = await source.resolveAudioRanges([...ids])
      for (const id of ids) {
        const location = locations.get(id)
        if (!location?.path || location.media_range.asset_id !== id) {
          throw new Error(`Audio asset '${id}' has no project media range`)
        }
        const { offset, length } = location.media_range
        if (
          !Number.isSafeInteger(offset) ||
          offset < 0 ||
          !Number.isSafeInteger(length) ||
          length <= 0 ||
          !Number.isSafeInteger(offset + length)
        ) {
          throw new Error(`Audio asset '${id}' has an invalid project media range`)
        }
      }
      return locations
    }
    await mkdir(this.cacheDirectory, { recursive: true })
    const contentHashes = new Map(
      (await source.assetContentHashes([...ids])).map((asset) => [asset.id, asset.contentHash])
    )
    const result = new Map<string, string>()
    for (const id of ids) {
      const contentHash = contentHashes.get(id) ?? "unknown"
      const path = this.assetPath(id, contentHash)
      let pending = this.creating.get(path)
      if (!pending) {
        pending = this.ensureCached(path, id, source).finally(() => this.creating.delete(path))
        this.creating.set(path, pending)
      }
      await pending
      result.set(id, path)
    }
    return result
  }

  private async ensureCached(
    path: string,
    id: string,
    source: LargeObjectAssetReader
  ): Promise<void> {
    try {
      await access(path)
      return
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error
    }
    const temporary = `${path}.${randomUUID()}.tmp`
    try {
      await writeFile(temporary, await source.readAssetAudio(id))
      await rename(temporary, path)
    } finally {
      await rm(temporary, { force: true })
    }
  }
}
