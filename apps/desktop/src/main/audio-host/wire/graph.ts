// The graph wire shape is generated from the Rust protocol types by
// `mise run codegen:wire-types`. Editing it here would reintroduce the copy
// this replaced; change `crates/dsp-runtime/src/protocol/graph.rs` instead.
export type { LiveMixerGraph as AudioHostGraph } from "./generated/LiveMixerGraph"
import type { MediaFileRange } from "./generated/MediaFileRange"

export interface NativeAssetLocation {
  path: string
  media_range: MediaFileRange
}

export type AudioMediaLocation = string | NativeAssetLocation

export function clipSourceFields(location: AudioMediaLocation) {
  return typeof location === "string"
    ? { path: location }
    : { path: location.path, media_range: location.media_range }
}
