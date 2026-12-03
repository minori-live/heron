//! Standard MIDI File sources, instrument placements and project musical time.
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Write,
    path::Path,
};

mod edit;
mod names;
pub(crate) use names::LegacyNames;
pub mod takes;
pub use edit::{MidiClipGesture, MidiNoteChange, MidiPlacement};

use heron_dsp_runtime::{
    midi::{MidiFileFormat, NormalizedMidiTrack, NormalizedSmf, normalize_smf},
    protocol::{
        BinaryPayload, LiveMidiClip, LiveMidiEvent, LiveMidiNote, MidiEventBatch, MidiNoteBatch,
    },
    tempo::{TempoEvent, TempoMap, TimeSignatureEvent},
};
use heron_project_container::{Extent, ProjectWriter};
use heron_project_storage::{StorageTransaction, Value};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{self, Operation, blob, commit, operation, query, record, request_digest, text},
};

#[derive(Clone, Debug, Serialize)]
pub struct NewMidiChannel {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument: Option<crate::studio_plugins::PluginSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiTrackTarget {
    pub source_track: usize,
    pub channel_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiImport {
    pub tracks: Vec<MidiTrackTarget>,
    pub start_tick: u64,
    pub import_tempo: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MusicalArrangement {
    pub project_end_tick: u64,
    pub key_signature_events: Vec<KeySignature>,
    pub midi_clips: Vec<LiveMidiClip>,
    pub clip_names: BTreeMap<String, String>,
    /// Source or operation identities, in the same order as each runtime note batch.
    pub note_ids: BTreeMap<String, Vec<String>>,
    pub tempo_events: Vec<TempoEvent>,
    pub time_signature_events: Vec<TimeSignatureEvent>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySignature {
    pub tick: u64,
    /// Positive values count sharps, negative values count flats.
    pub fifths: i8,
    pub minor: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiSource {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidiImportSource {
    File(std::path::PathBuf),
    Embedded(MidiSource),
}

#[derive(Serialize, Deserialize)]
struct ClipEvents {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    notes: Vec<LiveMidiNote>,
    events: Vec<LiveMidiEvent>,
}

impl From<NormalizedMidiTrack> for ClipEvents {
    fn from(track: NormalizedMidiTrack) -> Self {
        Self {
            name: Some(names::track_name(track.name, track.source_track)),
            notes: track
                .notes
                .into_iter()
                .map(|note| LiveMidiNote {
                    start_tick: note.start_tick,
                    duration_ticks: note.duration_ticks,
                    channel: note.channel,
                    key: note.key,
                    velocity: note.velocity,
                    release_velocity: note.release_velocity,
                })
                .collect(),
            events: track
                .events
                .into_iter()
                .map(|event| LiveMidiEvent {
                    tick: event.tick,
                    channel: event.channel,
                    kind: event.kind.as_str().to_owned(),
                    data: BinaryPayload::inline(event.data),
                })
                .collect(),
        }
    }
}

fn pack(value: &impl Serialize) -> Result<Vec<u8>> {
    rmp_serde::to_vec_named(value).map_err(|err| std::io::Error::other(err).into())
}

fn unpack<T: DeserializeOwned>(value: &Value) -> Result<T> {
    rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
        .map_err(|_| DocumentError::InvalidDocument)
}

pub(super) fn tempo_map(tx: &StorageTransaction<'_>) -> Result<TempoMap> {
    let rows = query(
        tx.connection(),
        "SELECT tempo_map FROM musical_edit WHERE visible=1 AND tempo_map IS NOT NULL ORDER BY revision DESC LIMIT 1",
        [],
    )?;
    match rows.first() {
        None => Ok(TempoMap::default_120_bpm()),
        Some(row) => {
            let (tempos, signatures) = unpack(&row[0])?;
            TempoMap::new(tempos, signatures).map_err(|_| DocumentError::InvalidDocument)
        }
    }
}

pub(super) fn insert_edit(
    tx: &StorageTransaction<'_>,
    revision: i64,
    id: &str,
    map: Option<&TempoMap>,
) -> Result<()> {
    let value = match map {
        Some(map) => blob(&pack(&(map.tempo_events(), map.time_signature_events()))?)?,
        None => Value::Null,
    };
    query(
        tx.connection(),
        "INSERT INTO musical_edit(id,revision,tempo_map) VALUES(?1,?2,?3)",
        [text(id), Value::from_i64(revision), value],
    )?;
    record(tx.connection(), revision, "musical-edit", id, 0.0, 1.0)
}

fn stored_string(value: &Value) -> Result<String> {
    value
        .to_text()
        .map(str::to_owned)
        .ok_or(DocumentError::InvalidDocument)
}

fn stored_tick(value: &Value) -> Result<u64> {
    value
        .as_int()
        .and_then(|n| u64::try_from(n).ok())
        .ok_or(DocumentError::InvalidDocument)
}

impl StudioDocument {
    pub fn replace_key_signatures(
        &mut self,
        events: &[KeySignature],
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if events.first().is_none_or(|e| e.tick != 0)
            || events.iter().any(|e| !(-7..=7).contains(&e.fifths))
            || events.windows(2).any(|p| p[0].tick >= p[1].tick)
        {
            return Err(DocumentError::InvalidCommand);
        }
        let encoded = pack(&events)?;
        self.mixer_edit(
            "key-signatures",
            &[&encoded],
            expected,
            op,
            |tx, revision| {
                insert_edit(tx, revision, op, None)?;
                query(
                    tx.connection(),
                    "INSERT INTO key_signature_edit(edit_id,events) VALUES(?1,?2)",
                    [text(op), blob(&encoded)?],
                )?;
                Ok(())
            },
        )
    }
    pub fn musical_arrangement(&self) -> Result<MusicalArrangement> {
        let tx = self.working.db().read_transaction()?;
        let map = tempo_map(&tx)?;
        let keys = query(
            tx.connection(),
            "SELECT k.events FROM key_signature_edit k JOIN musical_edit e ON e.id=k.edit_id WHERE e.visible=1 ORDER BY e.revision DESC LIMIT 1",
            [],
        )?;
        let key_signature_events = match keys.first() {
            Some(row) => unpack(&row[0])?,
            None => vec![KeySignature::default()],
        };
        let mut midi_clips = Vec::new();
        let mut clip_names = BTreeMap::new();
        for row in query(
            tx.connection(),
            "SELECT c.id,c.channel_id,c.start_tick,c.length_ticks,c.events,coalesce(o.source_offset,0),c.rowid,c.source_id,c.source_track FROM midi_clip c JOIN musical_edit e ON e.id=c.edit_id LEFT JOIN midi_clip_origin o ON o.clip_id=c.id LEFT JOIN midi_clip_hidden h ON h.clip_id=c.id WHERE e.visible=1 AND coalesce(h.hidden,0)=0 ORDER BY c.start_tick,c.id",
            [],
        )? {
            let content: ClipEvents = unpack(&row[4])?;
            let id = stored_string(&row[0])?;
            let name =
                self.legacy_midi_names
                    .resolve(&tx, content.name, &row[6], &row[7], &row[8])?;
            clip_names.insert(id.clone(), name);
            midi_clips.push(LiveMidiClip {
                id,
                channel_id: stored_string(&row[1])?,
                start_tick: stored_tick(&row[2])?,
                length_ticks: stored_tick(&row[3])?,
                source_offset_ticks: stored_tick(&row[5])?,
                notes: MidiNoteBatch::Inline {
                    notes: content.notes,
                },
                events: MidiEventBatch::Inline {
                    events: content.events,
                },
            });
        }
        let mut note_ids = edit::apply_changes(&tx, &mut midi_clips)?;
        let channels = crate::mixer_settings::visible_channels(tx.connection())?;
        midi_clips.retain(|clip| {
            let visible = channels.contains(&clip.channel_id);
            if !visible {
                note_ids.remove(&clip.id);
                clip_names.remove(&clip.id);
            }
            visible
        });
        midi_clips.sort_by(|a, b| (a.start_tick, &a.id).cmp(&(b.start_tick, &b.id)));
        Ok(MusicalArrangement {
            project_end_tick: stored_tick(
                &query(
                    tx.connection(),
                    "SELECT end_tick FROM studio_timeline WHERE singleton=1",
                    [],
                )?[0][0],
            )?,
            key_signature_events,
            midi_clips,
            clip_names,
            note_ids,
            tempo_events: map.tempo_events().to_owned(),
            time_signature_events: map.time_signature_events().to_owned(),
        })
    }

    pub fn replace_tempo_map(
        &mut self,
        tempos: Vec<TempoEvent>,
        signatures: Vec<TimeSignatureEvent>,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let map = TempoMap::new(tempos, signatures).map_err(|_| DocumentError::InvalidCommand)?;
        let bytes = pack(&(map.tempo_events(), map.time_signature_events()))?;
        let digest = request_digest(b"tempo-map", expected, &[&bytes]);
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            let rev = match operation(&tx, op, expected, &digest)? {
                Operation::Replay(n) => return Ok(n),
                Operation::Apply(n) => n,
            };
            insert_edit(&tx, rev, op, Some(&map))?;
            commit(tx, op, &digest, rev)
        })
    }

    pub fn midi_sources(&self) -> Result<Vec<MidiSource>> {
        let tx = self.working.db().read_transaction()?;
        let rows = query(
            tx.connection(),
            "SELECT DISTINCT s.id,s.name FROM midi_source s
             JOIN midi_clip c ON s.id=c.source_id JOIN musical_edit e ON c.edit_id=e.id
             WHERE e.visible=1 ORDER BY s.id",
            [],
        )?;
        rows.into_iter()
            .map(|row| {
                Ok(MidiSource {
                    id: stored_string(&row[0])?,
                    name: stored_string(&row[1])?,
                })
            })
            .collect()
    }

    pub fn read_midi_source(&self, id: &str) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.copy_midi_source(id, &mut bytes)?;
        Ok(bytes)
    }

    pub fn copy_midi_source(&self, id: &str, output: impl Write) -> Result<()> {
        let tx = self.working.db().read_transaction()?;
        Self::copy_midi_source_from(&tx, id, output)
    }

    fn copy_midi_source_from(
        tx: &StorageTransaction<'_>,
        id: &str,
        mut output: impl Write,
    ) -> Result<()> {
        let rows = query(
            tx.connection(),
            "SELECT lo_open(media_oid,262144) FROM midi_source WHERE id=?1",
            [text(id)],
        )?;
        let descriptor = rows.first().ok_or(DocumentError::InvalidCommand)?[0]
            .as_int()
            .ok_or(DocumentError::InvalidDocument)?;
        let mut digest = Sha256::new();
        loop {
            let rows = query(
                tx.connection(),
                "SELECT loread(?1,1048576)",
                [Value::from_i64(descriptor)],
            )?;
            let bytes = rows[0][0].to_blob().ok_or(DocumentError::InvalidDocument)?;
            if bytes.is_empty() {
                break;
            }
            output.write_all(bytes)?;
            digest.update(bytes);
        }
        if hex::encode(digest.finalize()) != id {
            return Err(DocumentError::InvalidDocument);
        }
        query(
            tx.connection(),
            "SELECT lo_close(?1)",
            [Value::from_i64(descriptor)],
        )?;
        Ok(())
    }

    pub fn import_midi(
        &mut self,
        path: &Path,
        plan: &MidiImport,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let name = path
            .file_name()
            .ok_or(DocumentError::InvalidCommand)?
            .to_string_lossy();
        let bytes = fs::read(path)?;
        self.import_midi_bytes(&name, &bytes, plan, &[], expected, op)
    }

    pub fn place_midi_source(
        &mut self,
        source: &MidiSource,
        plan: &MidiImport,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let bytes = self.read_midi_source(&source.id)?;
        self.import_midi_bytes(&source.name, &bytes, plan, &[], expected, op)
    }

    pub fn import_mapped_midi(
        &mut self,
        source: &MidiImportSource,
        plan: &MidiImport,
        channels: &[NewMidiChannel],
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let (name, bytes) = match source {
            MidiImportSource::File(path) => (
                path.file_name()
                    .ok_or(DocumentError::InvalidCommand)?
                    .to_string_lossy()
                    .into_owned(),
                fs::read(path)?,
            ),
            MidiImportSource::Embedded(src) => (src.name.clone(), self.read_midi_source(&src.id)?),
        };
        self.import_midi_bytes(&name, &bytes, plan, channels, expected, op)
    }

    fn import_midi_bytes(
        &mut self,
        name: &str,
        bytes: &[u8],
        plan: &MidiImport,
        channels: &[NewMidiChannel],
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        let id = hex::encode(hash);
        let digest = if channels.is_empty() {
            request_digest(
                b"import-midi",
                expected,
                &[&hash, name.as_bytes(), &pack(plan)?],
            )
        } else {
            request_digest(
                b"mapped-midi",
                expected,
                &[&hash, name.as_bytes(), &pack(plan)?, &pack(&channels)?],
            )
        };
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            let revision = match operation(&tx, op, expected, &digest)? {
                Operation::Replay(revision) => return Ok(revision),
                Operation::Apply(revision) => revision,
            };
            let parsed = normalize_smf(bytes, &tempo_map(&tx)?)
                .map_err(|_| DocumentError::InvalidCommand)?;
            let map = imported_map(plan, &parsed)?;
            insert_edit(&tx, revision, op, map.as_ref())?;
            for NewMidiChannel {id, name, instrument} in channels{
                if name.trim().is_empty()||!plan.tracks.iter().any(|t|t.channel_id==*id){return Err(DocumentError::InvalidCommand);}
                query(tx.connection(),"INSERT INTO mixer_channel(id,name,kind,sort_order,gain_db,output_id) VALUES (?1,?2,'instrument',(SELECT max(sort_order)+1 FROM mixer_channel),0,'output-1-2')",[text(id),text(name)])?;
                crate::track_order::insert(&tx, id, "instrument")?;
                if let Some(slot)=instrument {
                    if !slot.instrument || slot.channel!=*id {return Err(DocumentError::InvalidCommand);}
                    slot.insert(&tx)?;
                }
                query(tx.connection(),"INSERT INTO midi_import_channel(edit_id,channel_id) VALUES(?1,?2)",[text(op),text(id)])?;
            }
            let targets = track_targets(&tx, plan, &parsed)?;
            store_source(&tx, &mut self.writer, &id, name, bytes)?;
            let start = if plan.import_tempo {
                0
            } else {
                plan.start_tick
            };
            for (index, track) in parsed.tracks.into_iter().enumerate() {
                if let Some(channel) = targets.get(&index) {
                    insert_clip(
                        &tx,
                        op,
                        &format!("{op}/{}", track.source_track),
                        &id,
                        channel,
                        start,
                        track,
                    )?;
                }
            }
            commit(tx, op, &digest, revision)
        })
    }

    /// Include retained MIDI sources when validating a copied project. Hidden
    /// placements can come back into the graph through the saved undo stack.
    pub(crate) fn midi_extents(&self) -> Result<Vec<Extent>> {
        let tx = self.working.db().read_transaction()?;
        query(tx.connection(), "SELECT id,media_oid FROM midi_source", [])?
            .iter()
            .map(|row| {
                let mut digest = [0; 32];
                hex::decode_to_slice(
                    row[0].to_text().ok_or(DocumentError::InvalidDocument)?,
                    &mut digest,
                )
                .map_err(|_| DocumentError::InvalidDocument)?;
                let oid = row[1]
                    .as_int()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(DocumentError::InvalidDocument)?;
                let (offset, length) = tx
                    .contiguous_extent(oid)?
                    .ok_or(DocumentError::FragmentedMedia)?;
                Ok(Extent {
                    offset,
                    length,
                    digest,
                })
            })
            .collect()
    }
}

fn track_targets<'a>(
    tx: &StorageTransaction<'_>,
    plan: &'a MidiImport,
    parsed: &NormalizedSmf,
) -> Result<HashMap<usize, &'a str>> {
    if plan.tracks.is_empty()
        || (parsed.format == MidiFileFormat::Format2 && plan.tracks.len() != 1)
    {
        return Err(DocumentError::InvalidCommand);
    }
    let mut targets = HashMap::new();
    for track in &plan.tracks {
        let channel = query(
            tx.connection(),
            "SELECT id FROM mixer_channel WHERE id=?1 AND kind='instrument' AND visible=1",
            [text(&track.channel_id)],
        )?;
        if track.source_track >= parsed.tracks.len()
            || channel.is_empty()
            || targets
                .insert(track.source_track, track.channel_id.as_str())
                .is_some()
        {
            return Err(DocumentError::InvalidCommand);
        }
    }
    Ok(targets)
}

fn imported_map(plan: &MidiImport, parsed: &NormalizedSmf) -> Result<Option<TempoMap>> {
    if !plan.import_tempo {
        return Ok(None);
    }
    let (tempo, meter) = if parsed.format == MidiFileFormat::Format2 {
        let track = &parsed.tracks[plan.tracks[0].source_track];
        (&track.tempo_events, &track.time_signature_events)
    } else {
        (&parsed.tempo_events, &parsed.time_signature_events)
    };
    TempoMap::new(tempo.clone(), meter.clone())
        .map(Some)
        .map_err(|_| DocumentError::InvalidCommand)
}

fn insert_clip(
    tx: &StorageTransaction<'_>,
    edit: &str,
    clip_id: &str,
    source_id: &str,
    channel: &str,
    start: u64,
    track: NormalizedMidiTrack,
) -> Result<()> {
    let length = track.length_ticks;
    if start
        .checked_add(length)
        .is_none_or(|end| end > i64::MAX as u64)
    {
        return Err(DocumentError::InvalidCommand);
    }
    let index = i64::try_from(track.source_track).map_err(|_| DocumentError::InvalidCommand)?;
    let note_count = i64::try_from(track.notes.len()).map_err(|_| DocumentError::InvalidCommand)?;
    let events = pack(&ClipEvents::from(track))?;
    query(tx.connection(),
        "INSERT INTO midi_clip(id,edit_id,source_id,source_track,channel_id,start_tick,length_ticks,note_count,events)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        [text(clip_id), text(edit), text(source_id), Value::from_i64(index), text(channel),
         Value::from_i64(start as i64), Value::from_i64(length as i64), Value::from_i64(note_count), blob(&events)?],
    )?;
    Ok(())
}

fn store_source(
    tx: &StorageTransaction<'_>,
    writer: &mut ProjectWriter,
    id: &str,
    name: &str,
    bytes: &[u8],
) -> Result<()> {
    if query(
        tx.connection(),
        "SELECT id FROM midi_source WHERE id=?1",
        [text(id)],
    )?
    .is_empty()
    {
        let extent = writer.append_media(bytes)?;
        writer.sync_media()?;
        let oid = tx.create_extent(extent.offset, extent.length)?;
        query(
            tx.connection(),
            "INSERT INTO midi_source(id,name,media_oid) VALUES(?1,?2,?3)",
            [text(id), text(name), Value::from_i64(oid.into())],
        )?;
    }
    Ok(())
}
