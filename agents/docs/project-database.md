# Project Database Development Rules

## Studio and Live documents

A Studio audio region stores its start in 48 kHz project frames. Its trim
offset, length and fades use the asset's original sample rate. The native host
converts both ends to the active device rate before graph publication. Mixer
output routing and Sends share a cycle check. Send destination, tap, gain,
bypass and removal participate in document history. The Studio timeline and
Mixer commit those edits through the same document worker as Save and Bounce.

Studio stores the arrangement track order separately from Mixer channel order.
New audio and instrument tracks use per-kind numbering with a track-ID tie
break. Reordering, undo, Save and reopen preserve arrangement order.

An instrument track's MIDI input settings include its port, channel, recording
arm and input monitoring. New instruments start with monitoring on and recording
arm off.

The Studio catalog stores a BUS route as its first lane and a
mono or stereo width. An Aux listens to one lane or two adjacent lanes.
Feedback validation includes every Aux receiving either lane, including routes
through Sends and processor sidechains. A route can address an unoccupied lane.
Moving a plug-in between insert chains retains its instance identity, opaque
state and sidechain configuration. One undo restores its original position.

Live stores each custom channel color as a 24-bit RGB
value. Channels without a custom color use the mixer's default palette. Color
changes participate in rig history. Removing a channel also removes its color,
and undo restores both.

Splitting a region creates a second placement of the same asset and trims the
first in one undo step. Musical-time edits store tempo and meter maps by tick.
The key signature lane has a separate undoable map. The first marker in each
map stays at tick zero.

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

## Working data and durable publication

`project-document` owns the private working copy and document writer. Open
only Studio format 10 and Live format 5. MIDI events and plug-in state store
their bytes directly. Reject unsupported versions before rewriting any files. Preserve an original file and any outstanding recovery state
when an open or save fails.

`project-storage` opens an embedded Turso database in MVCC mode. Verify the
journal mode on open. Ordinary edits run on independent connections with
`BEGIN CONCURRENT`. Schema creation uses an exclusive writer transaction.
Register large-object functions on the caller's connection so nested SQL,
object mappings, edits and receipts share a transaction and its rollback.
Maintenance enumerates OIDs through `pg_largeobject_metadata`. Stable asset
IDs, OIDs and file offsets have distinct lifetimes. Scope object descriptors
to their connection and transaction. Keep exports under host control.

On conflict, retry an idempotent background operation against a new snapshot.
A user edit carries its expected revision. Reconcile any recorded receipt
before retrying the edit. Validate sparse reads, partial writes, rollback,
concurrent readers, large offsets and copy-on-write over immutable media.

Studio publishes alternating checksummed roots in one `.hrs` or `.heron` file.
Both extensions identify the same native format. Synchronize
media before the working document references it. Save appends and synchronizes
a sealed metadata snapshot before publishing its root. The working copy records
the saved digest for recovery. Readers pin a generation, keeping SQL out of
playback. Live has its own `.hrl` schema and publishes a sealed snapshot by
file replacement.

Save Copy writes a fresh container beside the destination, copies referenced base ranges, updates the isolated catalog, and verifies the audio and MIDI digests before publication. Undo history retains its media. Readers on the original file keep their offsets. Ordinary saves append a catalog and reuse media. The [storage measurements](benchmarks.md) describe the 1 GiB comparison that informed this layout.

Recording takes use a separate recovery directory keyed by project identity and path. The recorder reserves its journal before opening the input file. Finalization commits the asset and then its placement with distinct receipts. The journal survives discarding ordinary edits and retires after a saved revision contains the placement. Header repair operates on a copy of the interrupted take.

## Verification

Exercise creation, open, edit, undo, save, reopen and recovery in both document
types. Inject failures during media writes, metadata synchronization and root
publication. Reopening must select a complete generation. Exercise disk-full
retries, torn writes and a reader held across Save Copy on Windows. Retain
media reachable through the saved generations, working copy, recovery
journal, undo history, active recordings and pinned readers. Verify untrusted
files and ranges before allocating or copying data. Include operation IDs,
expected revisions and the observable result in failure tests.
