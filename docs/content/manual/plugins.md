---
title: VST® 3 and CLAP plug-ins
description: Discover, add, configure, and troubleshoot VST 3 and CLAP instruments and effects.
vstTrademark: true
---

# VST® 3 and CLAP plug-ins

Heron discovers VST 3 and CLAP instruments and effects in standard system and
user folders. Loaded plug-ins run in Heron's audio engine. A fatal fault in an
active plug-in can close the application.

For Audio Unit, VST 2, and AAX compatibility, see
[Supported backends and plug-in formats](supported-backends.md).

## Scan the catalog

Open **System settings → Plugins → Audio plug-ins**. The first scan checks
the system and user folders and saves the results. Choose **Rescan plug-ins**
after installing or updating a plug-in.

Heron uses separate probes to inspect VST 3 and CLAP modules and their channel
layouts. The settings page shows scan progress, available plug-ins, and modules
that could not be loaded.

## Add an instrument

Add an instrument channel, then select its **Instrument** input slot. Search by
name or vendor and choose the plug-in.

If the instrument supports more than one layout, choose its audio mode before
loading it. Instrument modes include mono and stereo output.

## Add an effect

On any compatible mixer channel:

1. select an empty slot under **Audio FX**;
2. search the VST 3 effect catalog;
3. choose a supported mode;
4. select the loaded insert to open its editor.

Effects may support mono, stereo, mono-to-stereo, or dual-mono layouts. An
unsupported mode remains unavailable in the picker.

## Open a plug-in editor

Click the instrument or effect name in Studio or Live. Click the same name
again to bring its window forward. Opening another plug-in closes the previous
editor. Both slots retain their settings.

Choose **Parameters** to edit the controls that the plug-in exposes to
Heron. This view also opens automatically when the plug-in cannot show its
own interface. Double-click a value to reset it. Choose **Editor** to
return to the plug-in view. Use **−** and **+** to change its size and
click the percentage to reset zoom.

In Live, **Edit** saves changes with the show. During **Perform**, use
**Capture** to keep changes. To manage individual overrides or MIDI Learn,
open the slot's mode badge and choose **Show parameters**.

## Heron EQ

**Heron EQ** is a bundled effect with up to 24 bands. Add it through an
**Audio FX** slot, then open its native editor.

The [Heron EQ chapter of the plug-in manual](../plugins/manual/heron-eq.md) covers band editing,
spectrum analysis, sidechain matching, output controls, and processing modes
for both the bundled and independent plug-in.

To apply a result from Plugin Analysis, follow
[Fit a parametric EQ](plugin-analysis.md#fit-a-parametric-eq).
For an overview and downloads for other DAWs, see the
[Heron EQ introduction](../plugins/heron-eq.md).

## Heron Revox

**Heron Revox** is a neural network vocoder for vocals. It helps remove phase
problems and supports pitch shifting up or down with much less loss, especially
for harmonies and similar vocal layers.

See the [Heron Revox introduction](../plugins/heron-revox.md) for the product
overview. The [plug-in manual chapter](../plugins/manual/heron-revox.md) is a
starter stub; TODO: expand control documentation when the editor UI is final,
and confirm whether Revox ships as a bundled Studio effect.

## Heron Repitch

**Heron Repitch** is a bundled realtime pitch shifter based on Rubber Band
LiveShifter. Add it through an **Audio FX** slot, then open its native editor.
Semitones and cents set the shift, Formant preserves vocal formants, Quality
chooses Faster or Finer, and Mix blends the shifted signal with latency-aligned
dry audio.

Heron delay-compensates the latency the plug-in reports. Repitch sets that
value from Rubber Band LiveShifter's start delay for the active quality and
pitch.

The [Heron Repitch chapter of the plug-in manual](../plugins/manual/heron-repitch.md)
covers the controls.

## Manage inserts

An insert can be:

- opened in its native editor;
- bypassed and enabled again;
- moved to another slot;
- removed;
- switched to another supported audio mode.

Changing or removing a plug-in is part of project history where the operation
supports undo.

## Route a side-chain input

In Studio, open **Side-chain** on the editor toolbar. Choose a source
channel for each available mono or stereo auxiliary input. Choose **None**
to disconnect an input. The editor reopens when a routing change replaces
the processor.

The source is the channel's post-pan signal: its plug-in chain, fader, mute,
solo, and pan all affect the side-chain. Hardware inputs and internal BUS slots
cannot be selected directly. Master, Output, the plug-in's own channel, and any
source that would create feedback are excluded.

The old selection remains active while the project change is pending. A failed
change leaves it untouched and displays a warning. If the project was saved but
the audio graph could not be deployed completely, the new selection remains
the project value and the editor reports the degraded audio state.

In Studio, open **Audio layout and sidechain** on the plug-in slot. In
Live, stop Perform and open the same control in the rack. Heron scans the
installed class and shows its supported layouts. Choose a source track under
the auxiliary input to use its post-pan audio as the key. Select **None** to
disconnect it. The saved project or show includes both selections.

## Missing or failed plug-ins

In Studio, an unavailable effect passes audio through. A missing instrument
stays silent while the other tracks play. The Mixer shows the cause on the slot.
Reinstall the same plug-in at its saved location and choose **Retry plug-in** to
restore its saved parameters. Opening and playing the project preserves the slot
and its stored state. To export with that processor omitted, choose **Bypass**
explicitly before bouncing.

Use [Plugin Analysis](plugin-analysis.md) to measure an independent effect chain's
response, harmonics, Hammerstein approximation and performance.

The project keeps a legal signal path when a stored plug-in is missing,
quarantined, or fails to start. Check the slot state and catalog status, then:

1. confirm that the correct plug-in and architecture are installed;
2. rescan the catalog;
3. restart Heron if the plug-in was installed while the host was active;
4. bypass or remove a plug-in that repeatedly fails.

Never assume two plug-ins with similar names or vendors are interchangeable;
their identifiers and saved state may differ.
