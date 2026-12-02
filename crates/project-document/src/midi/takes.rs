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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingMidiTake {
    pub id: String,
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
                },
            )?;
        }
        let take = self.read_midi_take(&id)?;
        if take.recording.track_id != track || take.start_tick != start_tick {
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
        Ok(PendingMidiTake {
            id: id.into(),
            start_tick: reservation.start_tick,
            placed: self.operation_revision(&operation)?.is_some(),
            recording: MidiRecordingTakeConfig {
                path: folder
                    .join("events.midijournal")
                    .to_str()
                    .ok_or(DocumentError::InvalidCommand)?
                    .into(),
                source_id: id.into(),
                clip_id: format!("{operation}/0"),
                track_id: reservation.track,
                port_id: None,
                channel: None,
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
        let reserved = self.read_midi_take(id)?;
        if reserved.placed {
            return Ok(());
        }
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
        let op = format!("midi-take-{id}");
        let expected = self.revision()?;
        let digest = request_digest(b"capture-midi", expected, &[hash.as_bytes(), id.as_bytes()]);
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
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            let revision = match operation(&tx, &op, expected, &digest)? {
                Operation::Apply(revision) => revision,
                Operation::Replay(_) => return Ok(()),
            };
            if query(
                tx.connection(),
                "SELECT id FROM mixer_channel WHERE id=?1 AND kind='instrument' AND visible=1",
                [text(&config.track_id)],
            )?
            .is_empty()
            {
                return Err(DocumentError::InvalidCommand);
            }
            insert_edit(&tx, revision, &op, None)?;
            store_source(
                &tx,
                &mut self.writer,
                &hash,
                &format!("Take {}.midijournal", &id[..8]),
                &bytes,
            )?;
            insert_clip(
                &tx,
                &op,
                &hash,
                &config.track_id,
                reserved.start_tick,
                track,
            )?;
            commit(tx, &op, &digest, revision)?;
            Ok(())
        })
    }
}
