---
title: MIDI Controls
description: Map hardware controls to commands, Mixer controls, and plug-in parameters.
---

# MIDI Controls

In Studio, open **Settings → MIDI control mappings** to create global hardware mappings.
Mappings remain available across projects and after a controller disconnects.
Heron reconnects them when the same device ID returns.

## Learn a control

1. Choose **Refresh MIDI ports** and select a controller, or keep **Learn from all ports**.
2. Choose an input mode and transform profile. Select a field in **Mixer targets**,
   a parameter in **Plug-in targets**, or an entry in **Application commands**.
3. Move a knob, encoder, pad, or key. Studio saves the first compatible message
   on the selected port. **Learn again** changes the hardware address while
   preserving the target. **Remove binding** deletes that mapping.

Learning pauses existing mappings. **Cancel Learn** or leaving Settings ends learning.
Disable an input to suspend its mappings while keeping the bindings available.
Studio and Live use their respective mappings when their workspace is active.

Several targets can share the same address. An unavailable plug-in leaves the
other mappings, instrument input and recording active.

## Input modes

- **Absolute** maps CC values 0–127 through an absolute transform profile.
- **Relative** requires an explicit 1/127, two's-complement, or binary-offset
  decoder. Heron does not guess encoder format.
- **Note** supports application commands and Mute/Solo toggles.

Commands and CC toggles fire on the transition from below 64 to 64 or above.
Absolute Mute/Solo uses zero for off and any non-zero value for on.

## Targets

Ordered Mixer targets use **Audio → Instrument → BUS → Master → Output**, then
the visible order within each category. Metronome and system channels are not
included. Reordering intentionally changes what an index controls.

Plug-in mappings use a project-unique control alias and stable parameter key.
Enter a lowercase alias in **Plug-in targets**, choose **Set alias**, then choose
**Show parameters**. The alias belongs to the project. Moving a
plug-in keeps its alias; deleting it leaves the global mapping unresolved. Only
visible, writable, automatable parameters can be selected.

## Transform profiles

**Target default** uses the DAW fader curve for absolute gain and Linear for
pan and plug-ins. Choose a profile and **Duplicate profile** to create a custom
curve. Set the segment boundaries, output levels and shaping to preview all
128 CC values. For a relative encoder, edit the base step and event-rate
acceleration points. **Save profile** applies the changes to all mappings using
it. **Export MIDI mappings** writes the bindings and custom
profiles to JSON. **Import MIDI mappings** accepts that file or the previous
desktop application's `settings.json`. Each absolute custom profile defines
segments covering the full 0–1 range. A segment can be linear, logarithmic,
exponential, stepped or S-shaped.

Relative profiles combine a base step with event-rate acceleration. The supplied
Normal profile has no acceleration and Fine makes smaller changes.

## Saving and Undo

Hardware adjustments mark the project's working copy dirty and leave the Undo
stack available for explicit edits. Save publishes Mixer values and native
plug-in state in the project file. Choosing Discard when closing restores the
last saved version.

Current does not include soft takeover, Mackie Control/HUI, hardware feedback,
controller displays, or Send targets.
