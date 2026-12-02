import type { WaveformPeakWindow, WaveformWindowRequest } from "@heron/contracts"
import { analyzeWaveform } from "@heron/dsp-node"
import type { AssetMaterializer } from "./asset-materializer"
import type { ProjectService } from "./project-service"

function validateRequest(request: WaveformWindowRequest): void {
  if (!request.id || request.id.length > 256) throw new TypeError("Invalid waveform source id")
  if (!Number.isSafeInteger(request.startFrame) || request.startFrame < 0) {
    throw new TypeError("Waveform start frame must be a non-negative integer")
  }
  if (!Number.isSafeInteger(request.endFrame) || request.endFrame < request.startFrame) {
    throw new TypeError("Waveform end frame must not precede its start")
  }
  if (
    !Number.isInteger(request.maxBuckets) ||
    request.maxBuckets < 1 ||
    request.maxBuckets > 4_096
  ) {
    throw new TypeError("Waveform bucket count must be between 1 and 4096")
  }
}

type WaveformWindowPayload = Omit<WaveformPeakWindow, "id">

function isValidWindow(window: WaveformWindowPayload | null): window is WaveformWindowPayload {
  if (!window) return false
  return (
    window.sampleRate > 0 &&
    window.channels > 0 &&
    window.framesPerBucket > 0 &&
    window.bucketCount >= 0 &&
    window.peaks.byteLength === window.bucketCount * window.channels * 8
  )
}

export class WaveformService {
  private readonly rebuilding = new Map<string, Promise<void>>()

  constructor(
    private readonly assets: Pick<AssetMaterializer, "materializeAsset">,
    private readonly projects: ProjectService
  ) {}

  private async rebuild(assetId: string): Promise<void> {
    const projectId = this.projects.current?.id
    if (!projectId) throw new Error("No project is open")
    const rebuildKey = `${projectId}:${assetId}`
    const existing = this.rebuilding.get(rebuildKey)
    if (existing) return existing
    const task = (async () => {
      const location = await this.assets.materializeAsset(
        assetId,
        this.projects.activeAssetReader()
      )
      const analyzed =
        typeof location === "string"
          ? await analyzeWaveform(location)
          : await analyzeWaveform(location.path, {
              assetId: location.media_range.asset_id,
              offset: location.media_range.offset,
              length: location.media_range.length
            })
      if (this.projects.current?.id !== projectId) return
      await this.projects.storeAssetWaveform(assetId, {
        sampleRate: analyzed.sampleRate,
        channels: analyzed.channels,
        frameCount: BigInt(analyzed.frameCount),
        levels: analyzed.waveformLevels.map((level) => ({
          framesPerBucket: level.framesPerBucket,
          bucketCount: level.bucketCount,
          peaks: new Uint8Array(level.peaks)
        }))
      })
    })().finally(() => this.rebuilding.delete(rebuildKey))
    this.rebuilding.set(rebuildKey, task)
    return task
  }

  async prepareMissing(): Promise<void> {
    const projectId = this.projects.current?.id
    if (!projectId) return
    try {
      const missing = await this.projects.assetsMissingWaveform(1)
      for (const assetId of missing) {
        if (this.projects.current?.id !== projectId) return
        try {
          await this.rebuild(assetId)
        } catch {
          // Derived caches never prevent a project from opening or playing.
        }
      }
    } catch {
      // A damaged/missing cache remains an unavailable waveform, not an open failure.
    }
  }

  async readAsset(request: WaveformWindowRequest): Promise<WaveformPeakWindow> {
    validateRequest(request)
    const projectId = this.projects.current?.id
    if (!projectId) throw new Error("No project is open")
    const readWindow = async () => {
      const value = await this.projects.readAssetWaveform(
        request.id,
        request.startFrame,
        request.endFrame,
        request.maxBuckets
      )
      if (this.projects.current?.id !== projectId)
        throw new Error("Project changed during waveform read")
      return value
    }
    let window = await readWindow()
    if (!isValidWindow(window)) {
      await this.rebuild(request.id)
      if (this.projects.current?.id !== projectId)
        throw new Error("Project changed during waveform read")
      window = await readWindow()
    }
    if (!isValidWindow(window)) throw new Error("Waveform cache could not be generated")
    return { id: request.id, ...window }
  }
}
