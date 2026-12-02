use super::*;
use crate::takes::{TakeIssue, journal_path, retire, take_id, write_reservation};
use heron_dsp_runtime::{
    midi_journal::{journal_records_to_take, recover_midi_journal},
    protocol::MidiRecordingTakeConfig,
};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Reservation {
    track: String,
    start_tick: u64,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    input: crate::MidiTrackInput,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingMidiTake {
    pub id: String,
    pub group: String,
    pub start_tick: u64,
    pub placed: bool,
    pub recording: MidiRecordingTakeConfig,
}

impl StudioDocument {
    fn midi_take_dir(&self) -> PathBuf {
        self.takes_path.join("midi")
    }

    pub fn reserve_midi_take(
        &self,
        track: &str,
        start_tick: u64,
        operation_id: &str,
    ) -> Result<PendingMidiTake> {
        let input = self.midi_track_inputs()?.remove(track).unwrap_or_default();
        self.reserve_midi_input(track, start_tick, operation_id, None, input)
    }

    pub fn reserve_midi_group(
        &self,
        tracks: &[String],
        start_tick: u64,
        operation: &str,
    ) -> Result<Vec<PendingMidiTake>> {
        let mut seen = std::collections::BTreeSet::new();
        if tracks.is_empty() || operation.is_empty() || tracks.iter().any(|id| !seen.insert(id)) {
            return Err(DocumentError::InvalidCommand);
        }
        let inputs = self.midi_track_inputs()?;
        let group = take_id(operation);
        tracks
            .iter()
            .map(|id| {
                self.reserve_midi_input(
                    id,
                    start_tick,
                    &format!("{operation}/{id}"),
                    Some(group.clone()),
                    inputs.get(id).cloned().unwrap_or_default(),
                )
            })
            .collect()
    }

    fn reserve_midi_input(
        &self,
        track: &str,
        start_tick: u64,
        operation_id: &str,
        group: Option<String>,
        input: crate::MidiTrackInput,
    ) -> Result<PendingMidiTake> {
        if operation_id.is_empty()
            || start_tick >= i64::MAX as u64
            || !self
                .channels()?
                .iter()
                .any(|c| c.id == track && c.kind == "instrument")
        {
            return Err(DocumentError::InvalidCommand);
        }
        let id = take_id(operation_id);
        let root = self.midi_take_dir();
        if !journal_path(&root, &id)?.try_exists()? {
            write_reservation(
                &root,
                &id,
                &Reservation {
                    track: track.into(),
                    start_tick,
                    group: group.clone(),
                    input: input.clone(),
                },
            )?;
        }
        let take = self.read_midi_take(&id)?;
        if take.recording.track_id != track
            || take.start_tick != start_tick
            || take.recording.port_id != input.port_id
            || take.recording.channel != input.channel
            || take.group != group.as_deref().unwrap_or(&id)
        {
            return Err(DocumentError::OperationMismatch);
        }
        Ok(take)
    }

    fn read_midi_take(&self, id: &str) -> Result<PendingMidiTake> {
        let folder = journal_path(&self.midi_take_dir(), id)?;
        let reservation: Reservation =
            rmp_serde::from_slice(&fs::read(folder.join("take.msgpack"))?)
                .map_err(|_| DocumentError::InvalidDocument)?;
        let operation = format!("midi-take-{id}");
        let clip_id = format!("{operation}/0");
        let tx = self.working.db().read_transaction()?;
        Ok(PendingMidiTake {
            id: id.into(),
            group: reservation.group.unwrap_or_else(|| id.into()),
            start_tick: reservation.start_tick,
            placed: !query(
                tx.connection(),
                "SELECT id FROM midi_clip WHERE id=?1",
                [text(&clip_id)],
            )?
            .is_empty(),
            recording: MidiRecordingTakeConfig {
                path: folder
                    .join("events.midijournal")
                    .to_str()
                    .ok_or(DocumentError::InvalidCommand)?
                    .into(),
                source_id: id.into(),
                clip_id,
                track_id: reservation.track,
                port_id: reservation.input.port_id,
                channel: reservation.input.channel,
            },
        })
    }

    pub fn midi_take_inventory(&self) -> Result<(Vec<PendingMidiTake>, Vec<TakeIssue>)> {
        let root = self.midi_take_dir();
        let mut takes = Vec::new();
        let mut issues = Vec::new();
        if root.try_exists()? {
            for entry in fs::read_dir(&root)? {
                let entry = entry?;
                let name = entry.file_name();
                let Some(id) = name.to_str() else { continue };
                if journal_path(&root, id).is_err() || !entry.file_type()?.is_dir() {
                    continue;
                }
                match self.read_midi_take(id) {
                    Ok(take) => takes.push(take),
                    Err(DocumentError::InvalidDocument | DocumentError::Io(_)) => {
                        issues.push(TakeIssue {
                            id: id.into(),
                            directory: entry.path(),
                        })
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        takes.sort_by(|a, b| a.id.cmp(&b.id));
        issues.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((takes, issues))
    }

    pub fn discard_midi_take(&self, id: &str) -> Result<()> {
        retire(&self.midi_take_dir(), id)
    }

    pub fn finish_midi_take(&mut self, id: &str) -> Result<()> {
        self.finish_midi_group(&[id.to_owned()])
    }

    pub fn finish_midi_group(&mut self, ids: &[String]) -> Result<()> {
        let mut keys = ids.to_vec();
        keys.sort();
        keys.dedup();
        let mut captures = Vec::new();
        for key in &keys {
            let take = self.read_midi_take(key)?;
            if !take.placed {
                captures.push(Captured::read(take)?);
            }
        }
        if captures.is_empty() {
            return Ok(());
        }
        let op = format!("record-midi-{}", take_id(&keys.join("/")));
        let expected = self.revision()?;
        let hashes = captures
            .iter()
            .map(|c| c.hash.as_bytes())
            .collect::<Vec<_>>();
        let digest = request_digest(b"capture-midi-group", expected, &hashes);
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            let revision = match operation(&tx, &op, expected, &digest)? {
                Operation::Apply(revision) => revision,
                Operation::Replay(_) => return Ok(()),
            };
            insert_edit(&tx, revision, &op, None)?;
            for captured in captures {
                let reserved = captured.reserved;
                let config = reserved.recording;
                if query(
                    tx.connection(),
                    "SELECT id FROM mixer_channel WHERE id=?1 AND kind='instrument' AND visible=1",
                    [text(&config.track_id)],
                )?
                .is_empty()
                {
                    return Err(DocumentError::InvalidCommand);
                }
                store_source(
                    &tx,
                    &mut self.writer,
                    &captured.hash,
                    &format!("Take {}.midijournal", &reserved.id[..8]),
                    &captured.bytes,
                )?;
                insert_clip(
                    &tx,
                    &op,
                    &config.clip_id,
                    &captured.hash,
                    &config.track_id,
                    reserved.start_tick,
                    captured.track,
                )?;
            }
            commit(tx, &op, &digest, revision)?;
            Ok(())
        })
    }
}

struct Captured {
    reserved: PendingMidiTake,
    bytes: Vec<u8>,
    hash: String,
    track: NormalizedMidiTrack,
}
impl Captured {
    fn read(reserved: PendingMidiTake) -> Result<Self> {
        let config = &reserved.recording;
        let journal = recover_midi_journal(&config.path)?;
        if journal.header.source_id != config.source_id
            || journal.header.clip_id != config.clip_id
            || journal.header.track_id != config.track_id
        {
            return Err(DocumentError::InvalidDocument);
        }
        let take = journal_records_to_take(&journal, reserved.start_tick);
        let bytes = fs::read(&config.path)?;
        let hash = hex::encode(Sha256::digest(&bytes));
        let track = NormalizedMidiTrack {
            source_track: 0,
            sequence: 0,
            name: "MIDI take".into(),
            length_ticks: take.length_ticks.max(1),
            notes: take.notes,
            events: take.events,
            tempo_events: vec![],
            time_signature_events: vec![],
            warnings: take.warnings,
        };
        Ok(Self {
            reserved,
            bytes,
            hash,
            track,
        })
    }
}
