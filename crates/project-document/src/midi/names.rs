use super::*;
use std::cell::RefCell;

pub(super) fn track_name(name: String, track: usize) -> String {
    if name.is_empty() {
        format!("MIDI Track {}", track + 1)
    } else {
        name
    }
}

/// Older region payloads contain only events. Read each original SMF at most once per open.
#[derive(Default)]
pub(crate) struct LegacyNames(RefCell<HashMap<String, Vec<String>>>);

impl LegacyNames {
    pub(super) fn resolve(
        &self,
        tx: &StorageTransaction<'_>,
        name: Option<String>,
        ordinal: &Value,
        source: &Value,
        track: &Value,
    ) -> Result<String> {
        if let Some(name) = name {
            return Ok(name);
        }
        let Some(source) = source.to_text() else {
            return Ok(format!("MIDI Clip {}", stored_tick(ordinal)?));
        };
        let track =
            usize::try_from(stored_tick(track)?).map_err(|_| DocumentError::InvalidDocument)?;
        let mut cache = self.0.borrow_mut();
        let tracks = match cache.entry(source.to_owned()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut bytes = Vec::new();
                StudioDocument::copy_midi_source_from(tx, source, &mut bytes)?;
                let names = if bytes.starts_with(b"MThd") {
                    heron_dsp_runtime::midi::preview_smf(&bytes)
                        .map_err(|_| DocumentError::InvalidDocument)?
                        .tracks
                        .into_iter()
                        .map(|t| track_name(t.name, t.source_track))
                        .collect()
                } else {
                    // Captured tracks store the performance journal in place of an SMF.
                    vec!["MIDI take".into()]
                };
                entry.insert(names)
            }
        };
        tracks
            .get(track)
            .cloned()
            .ok_or(DocumentError::InvalidDocument)
    }
}

impl StudioDocument {
    pub(super) fn midi_copy_origin(&self, id: &str) -> Result<(Value, Value, String)> {
        #[derive(Deserialize)]
        struct Title {
            name: Option<String>,
        }
        let tx = self.working.db().read_transaction()?;
        let rows = query(
            tx.connection(),
            "SELECT source_id,source_track,events,rowid FROM midi_clip WHERE id=?1",
            [text(id)],
        )?;
        let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
        let title: Title = unpack(&row[2])?;
        let name = self
            .legacy_midi_names
            .resolve(&tx, title.name, &row[3], &row[0], &row[1])?;
        Ok((row[0].clone(), row[1].clone(), name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OpenMode;

    #[test]
    fn old_event_payloads_recover_titles_from_the_published_smf() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("older.hrs");
        let smf = tmp.path().join("unrelated-filename.mid");
        fs::write(
            &smf,
            b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk\0\0\0\x0c\0\xff\x03\x04Keys\0\xff\x2f\0",
        )
        .unwrap();
        let mut doc = StudioDocument::create(&path, tmp.path()).unwrap();
        doc.add_channel(
            "instrument",
            "Different channel",
            "instrument",
            0,
            "channel",
        )
        .unwrap();
        doc.import_midi(
            &smf,
            &MidiImport {
                tracks: vec![MidiTrackTarget {
                    source_track: 0,
                    channel_id: "instrument".into(),
                }],
                start_tick: 0,
                import_tempo: false,
            },
            1,
            "import",
        )
        .unwrap();
        doc.create_midi_clip("instrument", 0, 960, 2, "blank")
            .unwrap();
        let tx = doc.working.db().transaction().unwrap();
        let old_payload = pack(&ClipEvents {
            name: None,
            notes: vec![],
            events: vec![],
        })
        .unwrap();
        query(
            tx.connection(),
            "UPDATE midi_clip SET events=?1",
            [blob(&old_payload).unwrap()],
        )
        .unwrap();
        tx.commit().unwrap();
        doc.save().unwrap();
        drop(doc);
        fs::remove_file(smf).unwrap();
        let mut doc = StudioDocument::open(&path, tmp.path(), OpenMode::Saved).unwrap();
        let arrangement = doc.musical_arrangement().unwrap();
        assert_eq!(arrangement.clip_names["import/0"], "Keys");
        assert_eq!(arrangement.clip_names["blank"], "MIDI Clip 2");
        let clip = arrangement
            .midi_clips
            .iter()
            .find(|clip| clip.id == "import/0")
            .unwrap();
        let placement = MidiPlacement {
            channel_id: "instrument".into(),
            start_tick: 100,
            source_offset_ticks: 0,
            length_ticks: 1,
        };
        doc.copy_midi_region(clip, &placement, false, 3, "copy")
            .unwrap();
        assert_eq!(
            doc.musical_arrangement().unwrap().clip_names["copy"],
            "Keys"
        );
    }
}
