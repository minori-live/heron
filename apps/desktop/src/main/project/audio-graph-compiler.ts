import {
  DEFAULT_PROJECT_END_TICK,
  resolvePluginProcessorAudioMode,
  type MixerChannelState,
  type MixerGraphSnapshot,
  type ProjectGraphSnapshot
} from "@heron/contracts"
import { trackFreezePlayback } from "@heron/project-model"
import type { AudioHostGraph } from "../audio-host"
import { clipSourceFields, type AudioMediaLocation } from "../audio-host/wire/graph"

export type RuntimeLatencyPolicy =
  | { type: "normal" }
  | {
      type: "low-latency"
      targetOutputChannelId: string
      pluginBudgetSamples: number
    }

export interface RuntimeGraphOptions {
  softwareMonitoringEnabled: boolean
  latencyPolicy: RuntimeLatencyPolicy
  /** Render this track from its live source instead of a current freeze file. */
  ignoreFreezeTrackId?: string
}

export class AudioGraphCompiler {
  compile(
    graph: MixerGraphSnapshot,
    assetPaths: ReadonlyMap<string, AudioMediaLocation>,
    options: RuntimeGraphOptions | boolean
  ): AudioHostGraph {
    const studio: ProjectGraphSnapshot | null =
      "tracks" in graph ? (graph as ProjectGraphSnapshot) : null
    const runtimeOptions: RuntimeGraphOptions =
      typeof options === "boolean"
        ? { softwareMonitoringEnabled: options, latencyPolicy: { type: "normal" } }
        : options
    const channelIdForTrack = (trackId: string): string => {
      const track = studio?.tracks.find((candidate) => candidate.id === trackId)
      if (!track) throw new Error(`Project track '${trackId}' was not found`)
      return track.channelId
    }
    const sourceFor = (id: string) => {
      const location = assetPaths.get(id)
      if (!location) throw new Error(`Project media asset '${id}' was not resolved`)
      return clipSourceFields(location)
    }
    const freezePlayback = new Map(
      (studio?.tracks ?? []).flatMap((track) => {
        if (track.id === runtimeOptions.ignoreFreezeTrackId) return []
        const playback = studio ? trackFreezePlayback(studio, track) : null
        return playback ? [[track.id, playback] as const] : []
      })
    )
    const omittedPluginIds = new Set(
      [...freezePlayback.values()].flatMap((playback) => playback.omitPluginIds)
    )
    return {
      sample_rate: graph.sampleRate,
      project_end_tick: studio?.projectEndTick ?? DEFAULT_PROJECT_END_TICK,
      latency_policy:
        runtimeOptions.latencyPolicy.type === "normal"
          ? { type: "normal" }
          : {
              type: "low-latency",
              target_output_channel_id: runtimeOptions.latencyPolicy.targetOutputChannelId,
              plugin_budget_samples: runtimeOptions.latencyPolicy.pluginBudgetSamples
            },
      channels: graph.channels.map((channel) => ({
        id: channel.id,
        name: channel.name,
        color: channel.color,
        kind: channel.kind,
        system_role: "systemRole" in channel ? (channel as MixerChannelState).systemRole : null,
        gain_db: channel.gainDb,
        pan: channel.pan,
        muted: channel.muted,
        soloed: channel.soloed,
        record_armed: "recordArmed" in channel ? (channel as MixerChannelState).recordArmed : false,
        input_monitoring:
          channel.kind === "instrument" &&
          (!("systemRole" in channel) || channel.systemRole === null)
            ? channel.inputMonitoring
            : runtimeOptions.softwareMonitoringEnabled &&
              (channel.kind === "audio" || channel.kind === "aux") &&
              channel.inputMonitoring &&
              (channel.inputSource === "hardware" || channel.inputSource === "application"),
        midi_input_port_id: channel.midiInput?.portId ?? null,
        midi_input_port_name: channel.midiInput?.portName ?? null,
        midi_input_channel: channel.midiInput?.channel ?? null,
        input_source: channel.inputSource ?? null,
        input_channels: channel.inputChannels,
        application_capture: channel.applicationCapture
          ? {
              platform: channel.applicationCapture.platform,
              bundle_identifier:
                channel.applicationCapture.platform === "macos"
                  ? channel.applicationCapture.bundleIdentifier
                  : null,
              executable_path: channel.applicationCapture.executablePath,
              executable_name: channel.applicationCapture.executableName,
              include_process_tree: channel.applicationCapture.includeProcessTree
            }
          : null,
        hardware_output_channels: channel.hardwareOutputChannels,
        output_channel_id: channel.outputChannelId ?? null,
        output_bus: channel.outputBus ?? null,
        output_format: channel.outputFormat ?? null
      })),
      sends: graph.sends.map((send) => ({
        id: send.id,
        source_channel_id: send.sourceChannelId,
        target_channel_id: send.targetChannelId ?? null,
        target_bus: send.targetBus ?? null,
        target_format: send.targetFormat ?? null,
        enabled: send.enabled,
        tap: send.tap,
        level_db: send.levelDb
      })),
      clips: [
        ...(studio?.audioClips ?? [])
          .filter((clip) => !freezePlayback.has(clip.trackId))
          .map((clip) => ({
            id: clip.id,
            channel_id: channelIdForTrack(clip.trackId),
            start_frame: clip.startFrame,
            source_offset_frames: clip.sourceOffsetFrames,
            length_frames: clip.lengthFrames,
            fade_in_frames: clip.fadeInFrames,
            fade_out_frames: clip.fadeOutFrames,
            ...sourceFor(clip.assetId)
          })),
        ...[...freezePlayback.entries()].map(([trackId, playback]) => ({
          id: `freeze:${trackId}`,
          channel_id: channelIdForTrack(trackId),
          start_frame: playback.startFrame,
          source_offset_frames: 0,
          length_frames: playback.lengthFrames,
          fade_in_frames: 0,
          fade_out_frames: 0,
          ...sourceFor(playback.assetId)
        }))
      ],
      plugins: graph.plugins
        .filter((plugin) => !omittedPluginIds.has(plugin.id))
        .map((plugin) => ({
          instance_id: plugin.id,
          instance_generation: 1,
          channel_id: plugin.channelId,
          role: plugin.role,
          slot_order: plugin.slotOrder,
          audio_mode: plugin.audioMode,
          duplicate_mono_output:
            plugin.audioMode === "mono-to-stereo" &&
            resolvePluginProcessorAudioMode(plugin.descriptor, plugin.audioMode) === "mono",
          enabled: plugin.enabled,
          aux_input_buses: plugin.descriptor.buses
            .filter(
              (bus) =>
                bus.direction === "input" &&
                bus.kind === "aux" &&
                (bus.channels === 1 || bus.channels === 2)
            )
            .map((bus) => ({
              input_port_key: bus.portKey,
              name: bus.name,
              channels: bus.channels,
              source_channel_id:
                plugin.sidechainInputs.find((route) => route.inputPortKey === bus.portKey)
                  ?.sourceChannelId ?? null
            })),
          latency_samples: 0,
          tail_samples: 0
        })),
      midi_clips: (studio?.midiClips ?? [])
        .filter((clip) => !freezePlayback.has(clip.trackId))
        .map((clip) => ({
          id: clip.id,
          channel_id: channelIdForTrack(clip.trackId),
          start_tick: clip.startTick,
          source_offset_ticks: clip.sourceOffsetTicks,
          length_ticks: clip.lengthTicks,
          notes: {
            storage: "inline",
            notes: clip.notes.map((note) => ({
              start_tick: note.startTick,
              duration_ticks: note.durationTicks,
              channel: note.channel,
              key: note.key,
              velocity: note.velocity,
              release_velocity: note.releaseVelocity
            }))
          },
          events: {
            storage: "inline",
            events: clip.events.map((event) => ({
              tick: event.tick,
              channel: event.channel,
              kind: event.kind,
              data: { storage: "inline", bytes: event.data }
            }))
          }
        })),
      tempo_events: (studio?.tempoMap.tempoEvents ?? [{ tick: 0, beatsPerMinute: 120 }]).map(
        (event) => ({
          tick: event.tick,
          beats_per_minute: event.beatsPerMinute
        })
      ),
      time_signature_events: (
        studio?.tempoMap.timeSignatureEvents ?? [{ tick: 0, numerator: 4, denominator: 4 }]
      ).map((event) => ({
        tick: event.tick,
        numerator: event.numerator,
        denominator: event.denominator
      }))
    }
  }
}
