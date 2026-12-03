# Project Database Development Rules

## Native implementation branch

A Studio audio region stores its start in 48 kHz project frames. Its trim
offset, length and fades use the asset's original sample rate. The native host
converts both ends to the active device rate before graph publication. Mixer
output routing and Sends share a cycle check. Send destination, tap, gain,
bypass and removal participate in document history. The Studio timeline and
Mixer commit those edits through the same document worker as Save and Bounce.

Native Studio catalog version 9 stores the arrangement track order separately
from the mixer channel order. New audio and instrument tracks use the same
per-kind numbering and track-ID tie break as the Electron Studio. An existing
project retains its visible track order when opened. Reordering tracks,
undoing, and saving operate on the arrangement order.

An instrument track's MIDI input settings include its port, channel, recording
arm and input monitoring. New instruments start with monitoring on and recording
arm off. Earlier settings without a monitoring field retain that default.

Since version 8 the native Studio catalog stores a BUS route as its first lane and a
mono or stereo width. An Aux listens to one lane or two adjacent lanes.
Feedback validation includes every Aux receiving either lane, including routes
through Sends and processor sidechains. A route can address an unoccupied lane.
Moving a plug-in between insert chains retains its instance identity, opaque
state and sidechain configuration. One undo restores its original position.

Native Live format version 4 stores each custom channel color as a 24-bit RGB
value. Channels without a custom color use the mixer's default palette. Color
changes participate in rig history. Removing a channel also removes its color,
and undo restores both. Opening an earlier native Live file upgrades its
private working copy. Save publishes the upgraded snapshot to the `.hrl` file.

Splitting a region creates a second placement of the same asset and trims the
first in one undo step. Musical-time edits store tempo and meter maps by tick.
The key signature lane has a separate undoable map. The first marker in each
map stays at tick zero. Reading a Studio catalog from earlier native previews
upgrades its private working copy. The published file changes on Save.

Studio stores the input, monitoring and record-enable settings for each audio
track. An input selects a hardware channel or pair, or a logical application
identity resolved at graph activation. With no armed tracks, Record uses the
selected track. Otherwise all armed audio and instrument tracks share the same
transport start position. Each audio track contributes one or two channels to
one interleaved recorder stream in mixer order, before monitoring.

The working directory holds that stream and a journal for each track with its
channel slice, BWF origin and timeline position. Stop splits complete frames
into per-track BWF files in bounded blocks, embeds the results and places each
region at the shared start. Following interruption, each take can be recovered
or discarded independently. The source stream stays available until Save or
Discard retires the final journal. The saved project contains the embedded
assets and their regions.

The native Studio audio test sends a constant stereo reference through the
mock duplex device, records its left and right inputs on separate mono tracks
and checks the recovered levels against +0.25 and −0.50. The document recovery
test interrupts an interleaved write, recovers one track, reopens and recovers
the other. On Windows, `cargo test -p heron-native-desktop
windows_process_loopback_records_two_regions -- --ignored` starts an owned
silent WASAPI session. It verifies the selected PID, two recording starts and
stops, stereo region placement and portable reopen. It uses the mock device
for Studio output. macOS uses a Core Audio process tap under the same project
contract. The Windows run does not exercise macOS recording permission.

Track freeze renders either the source or the pre-fader signal using separate
offline plug-in instances. One document transaction publishes the render extent,
its channel reference and undo record. Reopening or bouncing uses the render
while its source fingerprint matches. Editing a baked source restores live
playback. Unfreeze and undo retain the original regions and plug-in state.

The Rust document service runs an embedded Turso 0.8.4 working database in MVCC mode. Ordinary edits use separate connections and `BEGIN CONCURRENT`. Schema creation uses an exclusive writer transaction. The host registers SQL large-object functions on the actual transaction connection. Their nested statements share its effects and rollback. Maintenance enumerates OIDs in the local `pg_largeobject_metadata` table. The native implementation exposes a host-authorized export destination and supports range reads, sparse offsets, and copy-on-write over an extent. The [migration plan](native-desktop-storage-refactor-plan.md) describes the target compatibility scope.

Studio publishes alternate checksummed roots in a single `.hrs` or `.heron` file. Media bytes are synchronized before the working document references them. Save appends a sealed metadata snapshot and synchronizes it before the new root. The working copy records its saved snapshot digest for recovery. A reader pins its selected generation. Live uses an independent `.hrl` schema and publishes its sealed snapshot by file replacement. The development host and Electron addon share the Rust document service. The Electron workers described below own the shipping desktop format until cutover.

Save Copy writes a fresh container beside the destination, copies referenced base ranges, updates the isolated catalog, and verifies the audio and MIDI digests before publication. Undo history retains its media. Readers on the original file keep their offsets. Ordinary saves append a catalog and reuse media. The [storage measurements](benchmarks.md) describe the 1 GiB comparison that informed this layout.

Recording takes use a separate recovery directory keyed by project identity and path. The recorder reserves its journal before opening the input file. Finalization commits the asset and then its placement with distinct receipts. The journal survives discarding ordinary edits and retires after a saved revision contains the placement. Header repair operates on a copy of the interrupted take.

## Shipping Electron database

This document defines the implemented architecture and non-negotiable development
rules for the Heron project database. It applies to all work involving PGlite,
Drizzle, project persistence, project archives, or database-facing IPC.

The former handwritten migration array, generic SQL proxy, and desktop-service
SQL transport were removed in the pre-release database rewrite. Do not
reintroduce them as compatibility layers.

## Source of Truth

`packages/project-db/src/schema.ts` composes the Studio database;
`packages/project-db/src/live-schema.ts` defines the independent Live database.
Shared Mixer tables live in `mixer-schema.ts`, with fresh common Channel column
builders in `mixer-core-schema.ts`. Studio adds recording/system columns, tracks,
clips, media and musical timing. Live owns only its root Mixer, configuration,
MIDI bindings, Set/Patch scalar overrides, complete plug-in state headers/chunks
and captured plug-in parameter values. Layer state uses bytea chunks and an
independent header so an explicit empty state remains distinguishable from
inheritance. Baseline replacement restores layer state after replacing root
plug-in rows in the same transaction. These Drizzle declarations
are the structural source of truth. Shared Mixer readers must not query Studio tables.

- Define every table, column, default, primary key, foreign key, unique
  constraint, check constraint, and index in the Drizzle schema.
- Define physical foreign keys and Drizzle `relations()` metadata. Relations
  improve typed queries but do not create database constraints, so neither form
  may replace the other.
- Give self-references and multiple relations between the same pair of tables
  explicit names. Mixer output routing and send source/target relations must
  not depend on relation inference.
- Keep database column types and inferred TypeScript types aligned. Do not
  recreate database row interfaces by hand.
- Encode row-local invariants as schema constraints. Validate workflow and
  cross-row invariants in the typed repository transaction that performs the
  mutation.

The normalized project model has one truth source for each value:

- The `project` row owns project name, sample rate, and waveform display mode.
- Tempo and time-signature maps own musical timing. The event at tick zero is
  required by application transactions; tempo or time-signature snapshot
  columns must not be duplicated in `project`.
- A new project seeds its initial project row, 120 BPM tempo event, tick-zero
  time signature, Master, Output 1-2, and Audio 1 in one transaction after
  the matching schema template loads.

## Migration Workflow

Use the Drizzle code-first migration workflow:

1. Change the Drizzle schema.
2. Run `pnpm db:generate`, backed by `drizzle-kit generate`.
3. Review the generated SQL and Drizzle metadata together.
4. Run `pnpm db:check`, project-database integration tests, and
   the desktop main production build.
5. Commit the schema change and generated migration artifacts in the same
   change.

The following rules are mandatory:

- Never hand-maintain TypeScript arrays of DDL statements or a custom migration
  journal.
- Before project-format stability, schema resets replace the complete generated
  history with one fresh baseline. After stability is declared, migrations
  become append-only and existing generated artifacts must not be edited.
- Apply migrations in application code with
  `drizzle-orm/pglite/migrator`; do not loop over SQL strings with PGlite
  `exec`.
- The Electron main build must copy the committed migration directory to
  `out/drizzle` for Studio and `out/drizzle-live` for Live. Each worker resolves
  its own directory relative to `import.meta.url`; tests use the same committed
  migration directories directly.
- The Electron main build must also generate
  `out/project-template.pglite.gz` and `out/live-template.pglite.gz` from the
  respective migrations. Each template contains its schema and migration
  journal but no document instance rows. New documents load the matching
  template and do not run the migrator.
- Migrations describe structure. Deterministic new-project seed data belongs in
  the project creation transaction, not in a data migration.
- A custom SQL migration requires an explicit review note explaining why
  Drizzle cannot express the change. It is an exception, not a convenience.

Heron has not released a stable project format. Until that policy changes, old
development archives receive no migration, backfill, or compatibility
guarantee. A rewritten baseline may allow an old archive to fail naturally.
Do not add compatibility branches unless the product policy is changed first.

## Runtime Ownership and Process Boundaries

The native PGlite client and Drizzle database instance belong exclusively to
the project worker.

```text
Vue / Pinia
  -> named preload method
  -> validated Electron main handler
  -> ProjectService typed method
  -> typed project-worker request
  -> Drizzle + PGlite
```

- Do not expose SQL text, query methods, transaction batches, table names, or
  arbitrary predicates through contracts, preload, or worker protocols.
- Do not add a generic `query`, `execute`, `transaction`, or database command
  IPC channel.
- Renderer code must not create a Drizzle proxy or import persistence rows as
  UI models. Define narrow serializable DTOs in `@heron/contracts`.
- Main-process services call named `ProjectService` methods. The service owns
  dirty-state updates and refreshes session configuration when a mutation
  changes configuration or the tick-zero time signature.
- The worker protocol may use a discriminated union internally, but every
  operation must have typed input and output with one documented business
  purpose.

Typical worker operations include project configuration, asset summaries,
mixer persistence snapshots, atomic project commands, MIDI import, plug-in
state persistence, recording-track lookup, waveform cache lookup, and asset
deletion. Adding a new operation is preferable to reopening arbitrary SQL
access.

## Query and Transaction Rules

Use the native PGlite Drizzle driver and ORM/query-builder APIs for all ordinary
database work:

- Use typed `select`, relational queries, joins, inserts, updates, deletes,
  ordering, conflict handling, and returning clauses.
- Use `db.transaction()` in the worker for multi-step mutations. The
  `pg-proxy` driver does not provide a valid substitute for worker-owned
  transactions.
- Convert `ProjectCommand` patches with per-entity typed mappers and
  `.update(table).set(patch)`. Never interpolate table or column names.
- Batch related inserts where Drizzle supports them, including MIDI notes,
  MIDI events, waveform levels, and plug-in state updates.
- Preserve atomicity across persistence invariants. Channel deletion and
  rerouting, tempo-map replacement, MIDI source plus clip creation, project
  configuration updates, and asset cleanup must each commit or roll back as a
  unit.
- Return named typed objects. Do not pass `unknown[][]` row arrays across
  process boundaries or decode columns by numeric position.
- Apply a project command and decode its resulting snapshot inside the same
  SQL transaction. A snapshot failure must roll back the write, so a retained
  prepared token always means the command has not committed. Main acknowledges
  the worker's committed result only after retaining its own terminal response;
  see [command receipts](architecture.md#project-command-receipts-and-admission)
  for reconciliation and acknowledgement ownership.
- Reuse unchanged MIDI content and plug-in state rows only within their owning
  database instance. Metadata and descriptor decoding remain inside the command
  transaction. Serialize cache reads/writes, invalidate affected payloads, and
  publish tentative cache content only after commit. See
  [cache details](#templates-media-and-cache-details).
- Bound MIDI parameter batches inside one transaction. Adjacent equal note
  patches may be grouped; preserve different patches' order and failure behavior.
- Asset summaries must not fetch MIDI source bytes to compute their length.
  Import deduplication uses named, indexed content-hash lookups.

## Raw SQL Policy

Raw SQL is forbidden for normal CRUD, joins, ordering, filtering, migrations,
or transaction orchestration.

There are six narrowly owned production exceptions:

1. Drizzle `sql` expressions inside schema declarations for constraints,
   partial indexes, and typed defaults that cannot be expressed by the column
   builder alone.
2. A single project-database infrastructure module for PostgreSQL large-object
   primitives such as `lo_create`, `lo_open`, `lowrite`, `lo_close`, `lo_get`,
   `lo_export`, `pg_read_binary_file`, and `lo_unlink`.
3. A single save-time maintenance module for reading PostgreSQL's large-object
   catalog and executing `VACUUM (ANALYZE)`, which Drizzle cannot express as an
   ORM operation.
4. A single waveform infrastructure module for selecting one cached waveform
   level and returning a parameterized `substring(bytea)` window without
   materializing every complete level in JavaScript.
5. `internal/midi-rebase.ts` may use parameterized column-plus-delta expressions
   inside typed Drizzle updates; it may not orchestrate transactions or build
   complete SQL statements.
6. `internal/asset-metadata.ts` may use `octet_length(bytea)` inside typed Drizzle
   selects so summaries and hash lookups never retrieve MIDI source payloads.

Large-object calls must be parameterized and run inside the same Drizzle
transaction as their asset-row changes. Asset deletion selects the stored OID,
deletes the asset, and unlinks the large object transactionally. Do not restore
the handwritten unlink trigger or spread large-object SQL into services.

Audio large objects use PGlite's public binary file APIs and unique temporary
paths outside PGDATA, not bytea text serialization. Import keeps bounded chunks
and the enclosing asset transaction. Temporary files are cleaned up on success
and failure; cache seeding after a known import commit is best-effort and cannot
change the database outcome. Remaining bytea columns use the validated Node
Buffer codecs. No private serializer casts or raw-wire transaction bypasses are
permitted; see [cache details](#templates-media-and-cache-details).

Waveform slicing SQL must be parameterized, isolated to the documented module,
and preserve the typed `StoredWaveformWindow` interface. Ordinary waveform
metadata writes and cache replacement remain Drizzle operations.

Before creating a project archive, the worker compares
`pg_largeobject_metadata` with the asset table's OID references, unlinks
orphans in one transaction, then runs `VACUUM (ANALYZE)` outside that
transaction. Do not use `VACUUM FULL` in this path: PGlite archives the
physical data directory, and the rewrite can add enough WAL to make the
immediate archive larger. The final data-directory dump is uncompressed:
project large objects are predominantly already-compressed or high-entropy
audio, so gzip adds CPU and save latency without a reliable size benefit.
Stream the resulting Blob to the archive file while retaining file/directory
sync; do not allocate an additional archive-sized ArrayBuffer. Opening uses a
file-backed Blob. PGlite itself still materializes its physical archive.

Generated migration `.sql` files are generated artifacts and are excluded from
the production-source raw SQL rule.

An architecture test must scan production sources and fail if SQL templates,
low-level PGlite `query`/`exec`, or generic SQL transport types appear outside
the schema and large-object allowlist. Update the allowlist only when this
document is deliberately amended.

## Required Verification

Every database change must cover the relevant checks below.

### Schema and migrations

- A blank PGlite data directory migrates to the complete current schema.
- Running the migrator again is idempotent.
- Foreign-key cascade/restrict behavior, self-relations, unique constraints,
  partial indexes, and check constraints are exercised.
- `drizzle-kit check` passes.
- The production main build includes `out/drizzle` and the schema-only
  `out/project-template.pglite.gz`; the built worker can create a database from
  the template and migrate existing archives from the packaged migrations.

### Repository behavior

- Typed reads and writes round-trip without manual row-position mapping.
- A forced failure in every multi-step write rolls the entire transaction back.
- Tempo and time-signature replacements reject maps without tick-zero events.
- Project session configuration and dirty state remain synchronized after
  configuration and project-command mutations.

### Media behavior

- Large-object import, cancellation, duplicate detection, archive round-trip,
  deletion, failure cleanup, and save-time orphan reclamation leave no
  orphaned large objects.
- Saved archives are uncompressed PGlite data-directory dumps and remain
  directly loadable through `loadDataDir`.
- Waveform cache replacement, version invalidation, level selection, and asset
  cascade deletion remain correct.

### Process boundary

- Contracts, preload, renderer, and main services contain no generic SQL API.
- Pinia stores call named preload methods only.
- The raw SQL architecture test passes.
- Project-database integration tests, desktop unit/type checks, the desktop
  main build, and the full `mise run check` path pass before handoff.

## Review Checklist

Reject a database change if any answer below is no:

- Is the schema the complete structural source of truth?
- Are both database foreign keys and Drizzle relations defined?
- Was the migration generated and applied by Drizzle tooling?
- Is the database operation owned by the project worker?
- Does the operation use a named typed interface instead of SQL transport?
- Is ordinary persistence expressed through Drizzle?
- Is any unavoidable SQL isolated to the documented allowlist?
- Are transaction rollback, constraints, packaging, and process boundaries
  tested?

## Templates, media and cache details

Build templates atomically from committed migrations with the runtime migrator.
They contain schema/journal only, no runtime project identity or host architecture.
Package each compressed template beside its migrations/worker; watch builds may
reuse it until inputs change. Missing/invalid templates are invariant failures,
not permission to silently initialize an empty database. Seed runtime configuration,
musical defaults, Mixer, metronome and plug-in state in one creation transaction.
Existing archives and working copies use their supported migrator path.

Audio imports hash source bytes, decode WAV/BWF/MP3/FLAC off the callback, reject
layouts beyond mono/stereo, and produce canonical float32 BWF/waveforms before
import. Equal source hashes reuse the first asset identity/name; equal decoded
PCM from differently encoded sources does not imply equal assets. MIDI retains
original bytes with the same source-identity policy. Import, placement and MIDI
mapping have separate commits: failed placement must retain and report a
successfully imported asset. [Interaction design](interaction-design.md#project-asset-library)
owns browser placement/gesture behavior.

Payload caches belong to one ProjectDatabase instance. Always reread metadata
and decode descriptors inside command transactions, invalidate affected payloads
before the result read and publish tentative content only after commit. Closing/
reopening starts empty. Returned bytes cannot mutate cache state. Serialize reads
and mutations even for direct callers so an old read cannot publish after a new
write. MIDI edits reread affected clips; cascades/oversized ID sets may use a full
read. This reduces materialization, not every IPC graph copy.

Keep all bounded parameter chunks in the same transaction, below PostgreSQL's
bind limit. Group only adjacent equal note patches, preserving different-patch
order. Large-object temporary paths remain outside PGDATA, parameterized and
cleaned on success, failure or cancellation. A temporary file is never the durable
commit. No private serializer, custom PostgreSQL wire executor or transaction-mutex
bypass is permitted.
