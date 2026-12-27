---
title: Settings and audio devices
description: Configure the audio engine, devices, recording, display, and mixer presentation.
---

# Settings and audio devices

Application settings apply across projects. Project settings describe the
current session. For the platform compatibility matrix, see
[Supported backends and plug-in formats](supported-backends.md).

## First launch

On first launch, choose a light, dark, or system-following theme and an English
or Simplified Chinese interface. Theme and language preview immediately. Choose
whether to allow sending crash reports to Sentry. With reporting selected, choose
**Save and restart** to save your choices and restart Heron. Otherwise choose
**Continue**. The welcome setup appears once; if saving fails, retry without losing
your choices. If restart is cancelled or fails, your settings remain saved. Retry
the restart or continue and apply the choice on your next launch.
Existing installations also see setup once when upgrading to this version.

Reporting is optional and off by default. Enabling it takes effect after restarting
Heron; disabling it stops new uploads immediately. Reports already in flight may
finish. Change the preference anytime under **System settings → Display → General**.
Crash reports from the desktop application may be sent on the next launch
and can include file paths and crash memory. Withdrawing consent clears pending
reports. Heron does not send performance data or attach projects or recordings.
Only production releases send reports with your consent.

## Audio engine

Open **System settings → System → Engine** to see the current worker and
blocking thread counts. The audio engine runs inside Heron. To change thread
counts, choose **Apply on next launch** and reopen the application.

## Audio devices

Choose input and output devices independently, then select their channel
configuration and requested buffer size.

Heron can keep devices working when:

- input and output use different sample rates;
- devices have independent hardware clocks;
- their buffer sizes differ;
- the project sample rate differs from the output device.

The application reports when adaptive resampling, drift correction, or a buffer
fallback is active. These are useful compatibility mechanisms, but matching
device clocks and sample rates usually gives the simplest low-latency setup.

## Working without audio hardware

The backend list ends with **Mock**, which is always available and needs no
driver. It runs the engine, transport, mixer, and plug-ins normally, but it
routes playback back into a simulated input without opening a real device.

Use it to keep working when no interface is connected, when another application
is holding the device, or when you want to edit a project without producing
sound. Heron selects it automatically only when no other backend can be reached.

Mock devices run at 48 kHz in stereo, so
metering and the round-trip latency measurement still respond. Switch back to a
hardware backend when you need to hear the session.

## Buffer size

Smaller buffers reduce monitoring latency and increase deadline pressure.
Larger buffers improve stability at the cost of latency.

If XRUNs appear:

1. increase the buffer;
2. close CPU-heavy applications;
3. bypass expensive plug-ins;
4. check the performance monitor for timing pressure.

## Recording

Recording settings control software monitoring, capture format, and the swap
directory used for recoverable in-progress takes. Put the swap directory on a
drive with enough free space and reliable write performance.

The low-latency plug-in budget is 5 ms by default and accepts whole values from
0–50 ms. Moving the slider is local; releasing it publishes at most one graph
change. This budget covers plug-in and PDC graph latency, not device buffers,
ADC/DAC, sample-rate conversion, or input-ring latency. For its effect on live
paths, see [Low Latency Mode](low-latency-mode.md).

## Display

Choose:

- dark, light, or system-following color theme;
- English or Simplified Chinese interface language;
- general workspace presentation options;
- mixer display density and behavior.

Display and language changes apply immediately and are remembered on the
device.

The chosen language also applies to key names, control descriptions, dialogs,
and the startup screen on the next launch. New track, channel, and recording
names use the language selected when they are created. Existing names stay as
saved, including names you have edited.

## Project settings

Open **File → Project Settings** to edit settings stored with the project,
including the project name, session sample rate, musical meter, and waveform
display mode.

The meter denominator selector intentionally offers 1, 2, 4, 8, 16, and 32.
Other denominators are not currently supported; see **Supported meter
denominators** in [Tracks and clips](tracks-and-clips.md) for the timing and MIDI
compatibility details.

Changing session sample rate changes the project clock. Heron converts audio at
the device boundary when the hardware runs at a different rate.

## Application updates

Open **System settings → System → Updates** and choose **Check for updates**.
Eligible releases check automatically and download available updates after
audio has been idle for 30 seconds.

Once the download is ready, stop playback and recording, save and close the
project, then choose **Restart and update**. If a check or download fails,
choose **Check for updates** to retry. On Linux, in-app updates require the
AppImage. Update Nix installations through Nix.
