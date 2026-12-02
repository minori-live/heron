# Heron Studio

[![CI](https://github.com/minori-live/heron/actions/workflows/ci.yml/badge.svg)](https://github.com/minori-live/heron/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/minori-live/heron/graph/badge.svg)](https://codecov.io/gh/minori-live/heron)
[![Latest release](https://img.shields.io/github/v/tag/minori-live/heron?label=version)](https://github.com/minori-live/heron/releases/latest)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)
![Status](https://img.shields.io/badge/status-experimental-orange)

**From sketch to stage.**

Heron Studio is a free and open-source digital audio workstation for creating,
recording, and performing music. It aims to provide a fast, dependable creative
environment across Windows, macOS, and Linux—one that can follow an idea from
its first sketch to a finished production or a live stage.

Heron is currently experimental and under active development. It is not yet
recommended for production sessions or live performances.

## Vision

Music-making should not require choosing between creative freedom, technical
control, and reliable performance. Heron's long-term vision is a single,
coherent workspace that serves:

- **Composition and production** — arranging audio and MIDI, shaping sounds,
  automating ideas, and moving quickly from sketch to full arrangement.
- **Recording and mixing** — capturing performances with low latency, editing
  non-destructively, routing signals flexibly, and delivering a finished mix.
- **Live performance** — preparing material in the studio and bringing the same
  instruments, effects, routing, and musical ideas to the stage.

These workflows should reinforce one another through shared Mixer semantics and
an explicit Studio-to-Live path instead of becoming unrelated products.

## Project goals

- **High and predictable performance.** Keep the audio path low-latency,
  real-time safe, and stable as sessions grow.
- **A genuinely cross-platform experience.** Make the same core workflow and
  project available on Windows, macOS, and Linux while integrating well with
  each platform's audio system.
- **Freedom and user ownership.** Keep Heron free software, keep creative work
  under the user's control, and avoid making a service account or subscription
  a prerequisite for making music.
- **Interoperability.** Work with established plug-in ecosystems, audio and MIDI
  hardware, and common media formats rather than creating a closed island.
- **An approachable workflow with room to grow.** Support direct,
  discoverable creation without hiding the routing, timing, and processing
  control needed for demanding work.
- **Reliability from studio to stage.** Treat project integrity, recovery,
  diagnostics, and graceful handling of device or plug-in failures as product
  features.
- **A community-shaped tool.** Develop in the open so musicians, engineers,
  performers, and developers can inspect it, adapt it, and influence its
  direction.

## Current direction

The foundation is in place: a native real-time audio engine with ASIO® support
on Windows, project persistence, arrangement and mixer workflows, audio
recording, MIDI clips, and VST® 3 hosting. Live performance readiness is closed
in v0.5.0, with maintainer-confirmed workflow and two-hour hardware validation
on Windows, macOS, and Linux. The current product focus is Live project
delivery: standalone `.hrl` Live documents, hierarchical Set/Patch authoring,
project-owned controls, and a declarative performance UI. It also owns the
unfinished governance, documentation, automated validation, and evidence-record
work carried forward from v0.5.0. Studio creation completion follows that Live
project milestone. Large plug-in-format and built-in-rack expansions remain
backlog work unless they block that user path.

<img src="packages/ui/src/assets/VST_Compatible_Logo_Steinberg.svg" alt="VST Compatible" width="128">

VST is a registered trademark of Steinberg Media Technologies GmbH.

<img src="packages/ui/src/assets/ASIO_Compatible_Logo_Steinberg_BW.svg" alt="ASIO Compatible" width="128">

ASIO is a registered trademark of Steinberg Media Technologies GmbH.

Until 1.0, project formats and compatibility may change without a migration
guarantee. See the [roadmap](agents/docs/roadmap.md) for milestones and priorities.

## Native desktop preview

The native desktop on this branch can create and open single-file Studio
(`.hrs`, `.heron`) and Live (`.hrl`) projects. To run it from the checkout,
launch the host with the locked built-in plug-ins.

```sh
mise run dev
```

Copy a saved file to open it on another installation. The native format and
the published 0.9.1 Electron format are separate. Keep the published app
available for existing 0.9.1 projects. The [migration plan](agents/docs/native-desktop-storage-refactor-plan.md)
tracks the release checks. Use `mise run dev:electron` to start the earlier
desktop from the same checkout.

## User manual

The [Heron user manual](https://heron.minori.live/manual/) covers installation,
projects, recording, MIDI editing, mixing, plug-ins, audio-device setup, and
troubleshooting.

## Install

- **macOS:** `brew install --cask minori-live/tap/heron` (see the
  [Homebrew tap](https://github.com/minori-live/homebrew-tap)), or Nix:
  `nix run github:minori-live/heron`
- **Linux (Nix):** `nix run github:minori-live/heron` or
  `nix profile install github:minori-live/heron`
- **Windows / macOS / Linux installers:** download from
  [Releases](https://github.com/minori-live/heron/releases)

The Nix flake builds Heron from the selected source revision for Linux x64 and
arm64 and for Apple Silicon and Intel Macs. Use
`github:minori-live/heron/vX.Y.Z` to select a release tag. NixOS, nix-darwin,
and home-manager snippets are in the
[install guide](https://heron.minori.live/manual/install).

## Development

The repository uses a locked, project-managed toolchain. To start a development
build:

```sh
mise install
mise run dev
```

Run `mise run docs` to develop the VitePress website locally.

Contributor-facing details live outside this README:

- [Contributing guide](CONTRIBUTING.md)
- [Development environment](agents/docs/environment.md)
- [Architecture and real-time constraints](agents/docs/architecture.md)
- [Product roadmap](agents/docs/roadmap.md)
- [Performance benchmarks](agents/docs/benchmarks.md)
- [Continuous integration and releases](agents/docs/ci.md)

## License

Heron Studio is licensed under the
[GNU General Public License v3.0](LICENSE).
