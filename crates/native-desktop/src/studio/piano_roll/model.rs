use super::{LiveMidiClip, LiveMidiNote, Snapshot, notes};
use heron_project_document::midi::{MidiClipGesture, MidiNoteChange, MidiPlacement};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn key(clip: &str, note: &str) -> String {
    format!("{}:{clip}{note}", clip.len())
}
pub(super) fn global(c: &LiveMidiClip, n: &LiveMidiNote) -> u64 {
    c.start_tick
        .saturating_add(n.start_tick)
        .saturating_sub(c.source_offset_ticks)
}
pub(super) struct Item<'a> {
    pub clip: &'a LiveMidiClip,
    pub id: &'a String,
    pub note: &'a LiveMidiNote,
}
impl Item<'_> {
    pub fn key(&self) -> String {
        key(&self.clip.id, self.id)
    }
    pub fn tick(&self) -> u64 {
        global(self.clip, self.note)
    }
}
pub(super) fn visible<'a>(
    snap: &'a Snapshot,
    open: &BTreeSet<String>,
    active: &str,
) -> Vec<Item<'a>> {
    let mut result = Vec::new();
    for c in snap
        .musical
        .midi_clips
        .iter()
        .filter(|c| c.id == active || open.contains(&c.id))
    {
        let entries = snap
            .musical
            .note_ids
            .get(&c.id)
            .into_iter()
            .flatten()
            .zip(notes(c));
        result.extend(
            entries
                .filter(|(_, n)| {
                    n.start_tick + n.duration_ticks > c.source_offset_ticks
                        && n.start_tick < c.source_offset_ticks + c.length_ticks
                })
                .map(|(id, note)| Item { clip: c, id, note }),
        );
    }
    result
}
/// Start ticks in the desired changes use project time. Translate to each source
/// independently, growing placements and rebasing unedited notes and controller events.
pub(super) fn plan(
    snap: &Snapshot,
    desired: BTreeMap<String, Vec<MidiNoteChange>>,
) -> BTreeMap<String, MidiClipGesture> {
    let mut groups = BTreeMap::new();
    for (id, mut changes) in desired {
        let Some(c) = snap.musical.midi_clips.iter().find(|c| c.id == id) else {
            continue;
        };
        let mut start = c.start_tick;
        let mut end = c.start_tick + c.length_ticks;
        let mut touched = BTreeSet::new();
        for change in &changes {
            let n = match change {
                MidiNoteChange::Insert(n) => n,
                MidiNoteChange::Replace { id, note } => {
                    touched.insert(id.clone());
                    note
                }
                MidiNoteChange::Delete { id } => {
                    touched.insert(id.clone());
                    continue;
                }
            };
            start = start.min(n.start_tick);
            end = end.max(n.start_tick.saturating_add(n.duration_ticks));
        }
        let left = c.start_tick - start;
        let offset = c.source_offset_ticks.saturating_sub(left);
        let rebase = left.saturating_sub(c.source_offset_ticks);
        for change in &mut changes {
            if let MidiNoteChange::Insert(n) | MidiNoteChange::Replace { note: n, .. } = change {
                n.start_tick = n.start_tick - start + offset;
            }
        }
        if rebase > 0 {
            for (id, n) in snap
                .musical
                .note_ids
                .get(&c.id)
                .into_iter()
                .flatten()
                .zip(notes(c))
            {
                if !touched.contains(id) {
                    let mut note = n.clone();
                    note.start_tick = note.start_tick.saturating_add(rebase);
                    changes.push(MidiNoteChange::Replace {
                        id: id.clone(),
                        note,
                    });
                }
            }
        }
        let length = end - start;
        let placement =
            (start != c.start_tick || length != c.length_ticks || offset != c.source_offset_ticks)
                .then(|| MidiPlacement {
                    channel_id: c.channel_id.clone(),
                    start_tick: start,
                    length_ticks: length,
                    source_offset_ticks: offset,
                });
        groups.insert(
            id,
            MidiClipGesture {
                changes,
                placement,
                event_shift: rebase,
            },
        );
    }
    groups
}

pub(in crate::studio) fn inserted_keys(edit: &super::Edit, op: &str) -> Option<BTreeSet<String>> {
    let inserted = |clip: &str, changes: &[MidiNoteChange]| {
        changes
            .iter()
            .enumerate()
            .filter(|(_, change)| matches!(change, MidiNoteChange::Insert(_)))
            .map(|(i, _)| {
                let id = if i == 0 {
                    format!("edit/{op}")
                } else {
                    format!("edit/{op}/{i}")
                };
                key(clip, &id)
            })
            .collect::<Vec<_>>()
    };
    match edit {
        super::Edit::NoteGroups(groups) => Some(
            groups
                .iter()
                .flat_map(|(id, g)| inserted(id, &g.changes))
                .collect(),
        ),
        super::Edit::MidiNote { clip, change } => Some(
            inserted(clip, std::slice::from_ref(change))
                .into_iter()
                .collect(),
        ),
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use heron_dsp_runtime::protocol::MidiEventBatch;
    use heron_project_document::{
        OpenMode, StudioDocument,
        midi::{MidiImport, MidiTrackTarget},
    };

    #[test]
    fn editing_ghost_and_active_notes_preserves_source_identity_and_controller_timing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Part.hrs");
        let file = dir.path().join("Voices.mid");
        // Two notes and a CC at the start of the same SMF track.
        let track = [
            0, 0xb0, 7, 100, 0, 0x90, 60, 80, 120, 0x80, 60, 0, 0, 0x90, 64, 90, 120, 0x80, 64, 0,
            0, 255, 47, 0,
        ];
        let mut bytes = b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk".to_vec();
        bytes.extend((track.len() as u32).to_be_bytes());
        bytes.extend(track);
        std::fs::write(&file, bytes).unwrap();
        let mut doc = StudioDocument::create(&path, dir.path()).unwrap();
        doc.add_channel("keys", "Keys", "instrument", 0, "keys")
            .unwrap();
        for (i, (name, start_tick)) in [("first", 960), ("second", 1920)].into_iter().enumerate() {
            doc.import_midi(
                &file,
                &MidiImport {
                    tracks: vec![MidiTrackTarget {
                        source_track: 0,
                        channel_id: "keys".into(),
                    }],
                    start_tick,
                    import_tempo: false,
                },
                i as i64 + 1,
                name,
            )
            .unwrap();
        }
        let before = Snapshot::read(&doc).unwrap();
        let open = before
            .musical
            .midi_clips
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let items = visible(&before, &open, "");
        assert_eq!(items.len(), 4);
        let mut desired = BTreeMap::new();
        for item in items.iter().filter(|i| i.id == "source/0") {
            let mut note = item.note.clone();
            note.start_tick = if item.clip.start_tick == 960 {
                240
            } else {
                item.tick() + 240
            };
            note.key += 2;
            desired.insert(
                item.clip.id.clone(),
                vec![MidiNoteChange::Replace {
                    id: item.id.clone(),
                    note,
                }],
            );
        }
        let groups = plan(&before, desired);
        assert_eq!(groups.len(), 2);
        let mut invalid = groups.clone();
        invalid.insert(
            "zz-missing".into(),
            MidiClipGesture {
                changes: vec![MidiNoteChange::Delete {
                    id: "source/0".into(),
                }],
                ..Default::default()
            },
        );
        assert!(doc.edit_midi_note_groups(&invalid, 3, "invalid").is_err());
        assert_eq!(doc.musical_arrangement().unwrap(), before.musical);
        assert_eq!(doc.edit_midi_note_groups(&groups, 3, "gesture").unwrap(), 4);
        assert_eq!(doc.edit_midi_note_groups(&groups, 3, "gesture").unwrap(), 4);
        let edited = Snapshot::read(&doc).unwrap();
        let items = visible(&edited, &open, "");
        let mut positions = items
            .iter()
            .map(|i| (i.tick(), i.note.key))
            .collect::<Vec<_>>();
        positions.sort();
        assert_eq!(positions, [(240, 62), (1200, 64), (2160, 62), (2160, 64)]);
        let first = edited
            .musical
            .midi_clips
            .iter()
            .find(|c| c.start_tick == 240)
            .unwrap();
        let MidiEventBatch::Inline { events } = &first.events else {
            panic!("missing imported controller")
        };
        assert_eq!(events[0].tick + first.start_tick, 960);
        assert_eq!(
            items.iter().map(|i| i.key()).collect::<BTreeSet<_>>().len(),
            4
        );
        doc.undo(4, "undo-all").unwrap();
        assert_eq!(doc.musical_arrangement().unwrap(), before.musical);
        doc.redo(5, "redo-all").unwrap();
        doc.save().unwrap();
        drop(doc);
        let reopened = StudioDocument::open(&path, dir.path(), OpenMode::Ask).unwrap();
        assert_eq!(reopened.musical_arrangement().unwrap(), edited.musical);
    }
}
