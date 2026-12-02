import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { describe, expect, it, vi } from "vitest"
import { DEFAULT_METER_RETURN_RATE, METER_RETURN_RATES } from "@heron/contracts"
import { ApplicationSettingsStore } from "./application-settings"

describe("ApplicationSettingsStore", () => {
  it("stages audio selection for the native host without changing application settings", async () => {
    const directory = await mkdtemp(join(tmpdir(), "heron-native-preferences-"))
    const store = new ApplicationSettingsStore(directory)
    await store.update({ locale: "zh-cmn-Hans-CN" })
    const before = await readFile(store.path)
    const audio = {
      backend: "asio",
      inputDeviceId: "duplex",
      outputDeviceId: "duplex",
      bufferSize: 128
    } as const
    await store.rememberAudioForNative(audio)
    expect(
      JSON.parse(await readFile(join(directory, "native-audio-preferences.json"), "utf8"))
    ).toEqual(audio)
    expect(await readFile(store.path)).toEqual(before)
  })
  it("publishes consent only after commit and rotates the dump authority on every consent change", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-consent-commit-"))
    const committed = vi.fn()
    const store = new ApplicationSettingsStore(userData, committed)
    await store.update({ diagnosticsEnabled: true })
    const first = JSON.parse(await readFile(store.path, "utf8")) as {
      diagnosticsConsentEpoch: string
    }
    expect(committed).toHaveBeenLastCalledWith(true)
    await store.update({ theme: "dark" })
    expect(JSON.parse(await readFile(store.path, "utf8")).diagnosticsConsentEpoch).toBe(
      first.diagnosticsConsentEpoch
    )
    await store.update({ diagnosticsEnabled: false })
    const revoked = JSON.parse(await readFile(store.path, "utf8")) as {
      diagnosticsConsentEpoch: string
    }
    expect(revoked.diagnosticsConsentEpoch).not.toBe(first.diagnosticsConsentEpoch)
    expect(committed).toHaveBeenLastCalledWith(false)
    await store.update({ diagnosticsEnabled: true })
    expect(JSON.parse(await readFile(store.path, "utf8")).diagnosticsConsentEpoch).not.toBe(
      revoked.diagnosticsConsentEpoch
    )
    committed.mockClear()
    await mkdir(`${store.path}.tmp`)
    await expect(store.update({ diagnosticsEnabled: false })).rejects.toThrow()
    expect(committed).not.toHaveBeenCalled()
    expect((await store.get()).diagnosticsEnabled).toBe(true)
  })
  it("creates defaults and atomically persists validated recording settings", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-settings-"))
    const first = new ApplicationSettingsStore(userData)
    expect(await first.get()).toMatchObject({
      recordingBitDepth: "float32",
      theme: "system",
      locale: "en-US",
      meterPeakHold: "800ms",
      meterReturnRate: "iec-type-i",
      midiCenterCStandard: "roland-c4",
      softwareMonitoringEnabled: false,
      audioHostRuntime: {
        workerThreads: "auto",
        maxBlockingThreads: "auto"
      },
      tutorials: { autoStart: true, completedVersions: {} },
      pluginEditors: {}
    })
    await first.update({
      swapDirectory: join(userData, "custom-swap"),
      recordingBitDepth: "pcm24",
      theme: "light",
      locale: "zh-cmn-Hans-CN",
      meterPeakHold: "4s",
      midiCenterCStandard: "yamaha-c3"
    })
    const reloaded = await new ApplicationSettingsStore(userData).get()
    expect(reloaded).toMatchObject({
      swapDirectory: join(userData, "custom-swap"),
      recordingBitDepth: "pcm24",
      theme: "light",
      locale: "zh-cmn-Hans-CN",
      meterPeakHold: "4s",
      meterReturnRate: "iec-type-i",
      midiCenterCStandard: "yamaha-c3"
    })
  })

  it("requires welcome setup and explicit diagnostics consent for fresh and legacy settings", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-welcome-settings-"))
    const fresh = new ApplicationSettingsStore(userData)
    expect(await fresh.get()).toMatchObject({ welcomeCompleted: false, diagnosticsEnabled: false })
    await writeFile(
      join(userData, "settings.json"),
      JSON.stringify({ theme: "dark", diagnosticsEnabled: "yes" })
    )
    const legacy = new ApplicationSettingsStore(userData)
    expect(await legacy.get()).toMatchObject({
      theme: "dark",
      welcomeCompleted: false,
      diagnosticsEnabled: false
    })
    await legacy.update({
      theme: "light",
      locale: "zh-cmn-Hans-CN",
      diagnosticsEnabled: true,
      welcomeCompleted: true
    })
    expect(await new ApplicationSettingsStore(userData).get()).toMatchObject({
      theme: "light",
      locale: "zh-cmn-Hans-CN",
      diagnosticsEnabled: true,
      welcomeCompleted: true
    })
    await legacy.update({ diagnosticsEnabled: false })
    expect(await new ApplicationSettingsStore(userData).get()).toMatchObject({
      welcomeCompleted: true,
      diagnosticsEnabled: false
    })
  })

  it("does not persist welcome completion if another choice is invalid", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-welcome-invalid-"))
    const store = new ApplicationSettingsStore(userData)
    await expect(
      store.update({ welcomeCompleted: true, diagnosticsEnabled: "yes" as unknown as boolean })
    ).rejects.toThrow()
    expect(await new ApplicationSettingsStore(userData).get()).toMatchObject({
      welcomeCompleted: false,
      diagnosticsEnabled: false
    })
  })

  it("recovers and persists versioned tutorial preferences", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-tutorial-settings-"))
    await writeFile(
      join(userData, "settings.json"),
      JSON.stringify({ recordingBitDepth: "pcm24" }),
      "utf8"
    )
    const store = new ApplicationSettingsStore(userData)

    expect((await store.get()).tutorials).toEqual({ autoStart: true, completedVersions: {} })
    await store.update({
      tutorials: { autoStart: false, completedVersions: { "studio-basics": 1 } }
    })
    expect((await new ApplicationSettingsStore(userData).get()).tutorials).toEqual({
      autoStart: false,
      completedVersions: { "studio-basics": 1 }
    })

    await expect(
      store.update({
        tutorials: {
          autoStart: true,
          completedVersions: { "studio-basics": -1 }
        }
      })
    ).rejects.toThrow("non-negative integers")
  })

  it("defaults legacy files to Roland C4 and rejects unsupported center C standards", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-midi-center-c-"))
    await writeFile(
      join(userData, "settings.json"),
      JSON.stringify({ recordingBitDepth: "pcm24" }),
      "utf8"
    )
    const store = new ApplicationSettingsStore(userData)

    expect((await store.get()).midiCenterCStandard).toBe("roland-c4")
    await expect(
      store.update({ midiCenterCStandard: "scientific" as "roland-c4" })
    ).rejects.toThrow("Unsupported MIDI center C standard")
  })

  it("persists every supported meter return rate and rejects unknown values", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-meter-return-rate-"))
    const store = new ApplicationSettingsStore(userData)

    expect((await store.get()).meterReturnRate).toBe(DEFAULT_METER_RETURN_RATE)
    for (const meterReturnRate of METER_RETURN_RATES) {
      await store.update({ meterReturnRate })
      expect((await new ApplicationSettingsStore(userData).get()).meterReturnRate).toBe(
        meterReturnRate
      )
    }
    await expect(
      store.update({ meterReturnRate: "instant" as (typeof METER_RETURN_RATES)[number] })
    ).rejects.toThrow("Unsupported meter return rate")
  })

  it("migrates editor preferences and persists validated values by normalized class ID", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-editor-settings-"))
    const classId = "0123456789abcdef0123456789abcdef"
    await writeFile(
      join(userData, "settings.json"),
      JSON.stringify({
        pluginEditors: {
          [classId]: { mode: "parameters", zoomPercent: 125 },
          invalid: { mode: "native", zoomPercent: 100 },
          FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF: { mode: "native", zoomPercent: 401 }
        }
      }),
      "utf8"
    )

    const store = new ApplicationSettingsStore(userData)
    expect(await store.pluginEditorPreference(classId)).toEqual({
      mode: "parameters",
      zoomPercent: 125
    })
    expect(await store.pluginEditorPreference("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")).toEqual({
      mode: "native",
      zoomPercent: 100
    })

    await store.setPluginEditorPreference(classId, { mode: "native", zoomPercent: 200 })
    const reloaded = await new ApplicationSettingsStore(userData).get()
    expect(reloaded.pluginEditors["vst3:0123456789ABCDEF0123456789ABCDEF"]).toEqual({
      mode: "native",
      zoomPercent: 200
    })
    await expect(
      store.setPluginEditorPreference(classId, { mode: "native", zoomPercent: 49 })
    ).rejects.toThrow("50 to 400")
    await expect(
      store.setPluginEditorPreference("not-a-class-id", { mode: "native", zoomPercent: 100 })
    ).rejects.toThrow("Plugin type key")
  })

  it("persists validated embedded runtime thread settings through the dedicated path", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-runtime-settings-"))
    const store = new ApplicationSettingsStore(userData)
    await store.configureAudioHostRuntime({
      workerThreads: 3,
      maxBlockingThreads: 6
    })
    expect((await new ApplicationSettingsStore(userData).get()).audioHostRuntime).toEqual({
      workerThreads: 3,
      maxBlockingThreads: 6
    })
    await expect(
      store.configureAudioHostRuntime({
        workerThreads: 9,
        maxBlockingThreads: "auto"
      })
    ).rejects.toThrow("Worker threads")
  })

  it("persists whether the track header shows the freeze button", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-freeze-settings-"))
    await writeFile(
      join(userData, "settings.json"),
      JSON.stringify({ trackHeaderFreezeVisible: false }),
      "utf8"
    )
    const store = new ApplicationSettingsStore(userData)
    expect((await store.get()).trackHeaderFreezeVisible).toBe(false)
    await store.update({ trackHeaderFreezeVisible: true })
    expect((await new ApplicationSettingsStore(userData).get()).trackHeaderFreezeVisible).toBe(true)
    await expect(store.update({ trackHeaderFreezeVisible: "no" as never })).rejects.toThrow(
      "trackHeaderFreezeVisible must be a boolean"
    )
  })

  it("defaults legacy files to disabled and persists software monitoring through its named path", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-monitoring-settings-"))
    await writeFile(
      join(userData, "settings.json"),
      JSON.stringify({ recordingBitDepth: "pcm24" }),
      "utf8"
    )
    const store = new ApplicationSettingsStore(userData)

    expect((await store.get()).softwareMonitoringEnabled).toBe(false)
    await store.setSoftwareMonitoringEnabled(true)

    expect((await new ApplicationSettingsStore(userData).get()).softwareMonitoringEnabled).toBe(
      true
    )
  })

  it("persists one validated MIDI clock source and bounded per-port offsets", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-midi-settings-"))
    const store = new ApplicationSettingsStore(userData)

    await store.configureMidiInput({
      enabled: true,
      sourcePortId: "winmm:keyboard",
      sourcePortName: "Keyboard",
      inputOffsetsMs: {
        "winmm:keyboard": -12.5,
        "winmm:pads": 500
      }
    })

    expect((await new ApplicationSettingsStore(userData).get()).midiSync).toEqual({
      enabled: true,
      sourcePortId: "winmm:keyboard",
      sourcePortName: "Keyboard",
      inputOffsetsMs: {
        "winmm:keyboard": -12.5,
        "winmm:pads": 500
      }
    })
    await expect(
      store.configureMidiInput({
        enabled: true,
        sourcePortId: "winmm:keyboard",
        sourcePortName: null,
        inputOffsetsMs: {}
      })
    ).rejects.toThrow("ID and name")
    await expect(
      store.configureMidiInput({
        enabled: true,
        sourcePortId: null,
        sourcePortName: null,
        inputOffsetsMs: { port: 500.1 }
      })
    ).rejects.toThrow("-500 to 500")
  })

  it("persists validated keyboard and MIDI shortcut overrides", async () => {
    const userData = await mkdtemp(join(tmpdir(), "heron-shortcut-settings-"))
    const store = new ApplicationSettingsStore(userData)
    await store.configureShortcuts({
      keyboard: {
        "project.save": { code: "KeyK", modifiers: ["primary", "shift"] },
        "recording.toggle": null
      },
      midi: {
        "transport.toggle-playback": {
          portId: "controller-1",
          portName: "Studio Controller",
          channel: 0,
          type: "note",
          number: 36
        }
      }
    })

    expect((await new ApplicationSettingsStore(userData).get()).shortcuts).toEqual({
      keyboard: {
        "project.save": { code: "KeyK", modifiers: ["primary", "shift"] },
        "recording.toggle": null
      },
      midi: {
        "transport.toggle-playback": {
          portId: "controller-1",
          portName: "Studio Controller",
          channel: 0,
          type: "note",
          number: 36
        }
      }
    })
    await expect(
      store.configureShortcuts({
        keyboard: {},
        midi: {
          "transport.toggle-playback": {
            portId: "controller-1",
            portName: "Studio Controller",
            channel: 16,
            type: "note",
            number: 36
          }
        }
      })
    ).rejects.toThrow("Invalid MIDI shortcut")
  })
})
