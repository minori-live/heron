# Agent Guide

This file is the entry point for AI agents and automation working in this
repository. Keep project and agent-facing documentation under `agents/docs/`,
the VitePress website and user manual under `docs/`, and reusable agent skills
under `.agents/skills/`.

## Project Shape

- Product: experimental cross-platform desktop digital audio workstation
  (DAW).
- The desktop host in `crates/native-desktop` uses NSH 0.8. Cargo embeds
  `ui/App.tsx` via `nsh-bundler`. QuickJS composes the start page, navigation,
  windows and prompts. Rust owns interactive controls, drawing, document state
  and the embedded audio host. Shared controls live in `crates/native-ui`.
- `project-document` owns Studio and Live edits, `project-storage` owns Turso
  MVCC and SQL large objects, and `project-container` publishes Studio snapshots
  and immutable media. Only the current single-file formats are supported.
- `dsp-core` provides runtime-independent DSP. The desktop links `audio-host`
  directly for device streams, plug-ins, telemetry and bounded control queues.
  There is no audio helper process.
- Windows native builds must always include cpal's ASIO backend. Do not
  introduce an ASIO-free Windows build variant; Windows build hosts must provide
  LLVM/Clang, and runtime validation requires a 64-bit ASIO driver.
- The TSX view uses the typed components registered by the Rust host. Keep
  document handles, media, plug-in instances and audio state in Rust. Regenerate
  the component declarations with `mise run check:native-ui`.
- Use explicit resource handles and typed success and failure outcomes.
  Stateful mutations require one commit point, prepare/abort cleanup,
  idempotency or operation-status reconciliation, and a documented recoverable
  or quarantined failure state. Do not use exceptions, panics, ambient
  "current" resources or free-form error strings as protocol semantics.
- Keep UI work, filesystem access, allocation and blocking synchronization
  out of audio callbacks. Do not add process supervision, OS shared memory,
  or helper restart/reconciliation around the embedded runtime.
- Use the Node.js, pnpm, Rust and APM versions managed by `mise.toml` and
  `mise.lock`. pnpm manages the website and workspace tooling.
- Prefer TypeScript for hand-authored Node.js scripts and tool configuration.
  Run erasable TypeScript directly with the locked Node.js 26 runtime and check
  it with a dedicated `tsconfig` using `erasableSyntaxOnly`. Reserve `.mjs` and
  `.cjs` for generated files or bundle outputs whose consumers require those
  extensions.
- Treat 800 lines in a hand-authored production source file as a review trigger,
  and 1200 lines as a hard split threshold. New production files must not enter
  above 800 lines. Tests, generated sources, ABI declarations, and derived FFI
  may be reviewed exceptions. Keep binary entry points, package barrels, route
  views, and application composition roots thin; split by feature and ownership
  boundary rather than by arbitrary type categories. See
  `agents/docs/engineering-standards.md`.
- Treat Logic Pro as the default behavior reference for Mixer, channel-strip,
  routing, Send, plug-in-slot, and parameter gestures. Material deviations need
  a documented decision. See `agents/docs/interaction-design.md`.
- Tests must prove Heron-owned behavior at the narrowest useful boundary.
  Follow `agents/docs/testing.md` when adding, changing, or auditing tests;
  remove upstream conformance checks and duplicate evidence.
- Maintain current design and behavior in the existing owning documents by
  default. Agents MUST NOT create an ADR or mark one Accepted without an
  explicit maintainer request for that action; authorization to implement a
  change does not imply either. Touching persistence, protocols, threads,
  real-time behavior, dependencies, compatibility, or interactions does not
  automatically require an ADR. Briefly mention a candidate durable decision
  in the work summary or PR and continue authorized work; do not interrupt
  solely to ask whether an ADR is needed. Work beyond the authorized scope
  still requires maintainer direction. See `agents/docs/adr/README.md`.

## Common Commands

Use the project-managed toolchain:

```sh
mise install
mise run dev
mise run docs
mise run check
mise run check-fast
mise run build
mise run docs-build
mise run format
mise run format-check
mise run lint
```

`mise run check` runs formatting and lint checks, NSH and script type checks,
Rust and script tests, benchmark compilation and the website build. Use
`mise run check-fast` during the Rust edit loop. `mise run format` applies
formatting. `mise run format-check` and `mise run lint` provide the
corresponding non-mutating checks.

Always run project commands from a login shell so its normal startup files
activate the repository-managed Node.js, pnpm, Rust, and APM versions. On
Windows, use PowerShell 7 (`pwsh`), not Windows PowerShell 5.1
(`powershell.exe`).

```sh
mise run check
cargo --version
pnpm --version
```

Use narrower checks for focused work.

```sh
mise run check:native-ui
mise run rust:test
mise run test:js
mise run test:builtin-vst3
mise run test:vst3-fixtures
```

## Supporting Notes

- [Repository overview](README.md)
- [User manual](docs/content/manual/index.md)
- [Architecture and real-time constraints](agents/docs/architecture.md)
- [Architecture decision records](agents/docs/adr/README.md)
- [Product roadmap](agents/docs/roadmap.md)
- [Live performance product contract](agents/docs/product-live.md)
- [Engineering standards](agents/docs/engineering-standards.md)
- [Testing policy](agents/docs/testing.md)
- [Product interaction design](agents/docs/interaction-design.md)
- [Rust performance benchmarks](agents/docs/benchmarks.md)
- [Development environment](agents/docs/environment.md)
- [Native host and plug-in editor boundaries](agents/docs/native-call-boundary.md)
- [Project database development rules](agents/docs/project-database.md)
- [Agent development notes](agents/docs/README.md)
- [Plugin development standards](https://github.com/minori-live/heron-plugins/blob/main/agents/docs/README.md)
- [Agent skill dependencies](apm.yml)

## Documentation Boundary

Keep repository-wide agent instructions in `AGENTS.md`. The `docs/` workspace
is the public VitePress website: keep its content focused on the product landing
page and end-user manual. Place architecture, roadmap, performance, CI,
design-system, development-environment notes, agent workflows, permission
guidance, and implementation checklists under `agents/docs/`. Treat
`.agents/skills/` as APM-managed content derived from `apm.yml` and
`apm.lock.yaml` and checked into the repository for fresh agent checkouts;
update the dependency declarations instead of hand-editing installed skill
copies. Keep `apm_modules/` git-ignored as the local APM package cache. Do not
place temporary agent notes, generated output, or benchmark artifacts in either
documentation directory.
