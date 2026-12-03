use heron_dsp_runtime::protocol::{LiveMidiNote, MidiNoteBatch};
use heron_project_document::{OpenMode, StudioDocument, midi::MidiNoteChange};

#[test]
fn track_order_notes_and_region_gestures_survive_undo_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Composition.hrs");
    let work = temp.path().join("work");
    let mut doc = StudioDocument::create(&path, &work).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "track")
        .unwrap();
    doc.move_track("keys", 0, 1, "reorder").unwrap();
    doc.move_track("keys", 0, 1, "reorder").unwrap();
    let ids = |doc: &StudioDocument| {
        doc.channels()
            .unwrap()
            .into_iter()
            .filter(|c| c.id == "keys" || c.id == "audio-1")
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&doc), ["keys", "audio-1"]);
    doc.undo(2, "undo-order").unwrap();
    assert_eq!(ids(&doc), ["audio-1", "keys"]);
    doc.redo(3, "redo-order").unwrap();
    doc.rename_channel("keys", "Electric piano", 4, "rename")
        .unwrap();
    doc.set_workspace_note("", "Cues\nVerse II", 5, "project-note")
        .unwrap();
    doc.set_workspace_note("keys", "Pedal up", 6, "track-note")
        .unwrap();
    doc.create_midi_clip("keys", 0, 3840, 7, "chord").unwrap();
    let notes = |key| LiveMidiNote {
        start_tick: 57,
        duration_ticks: 480,
        key,
        velocity: 90,
        release_velocity: 35,
        channel: 1,
    };
    let gesture = [
        MidiNoteChange::Insert(notes(60)),
        MidiNoteChange::Insert(notes(64)),
        MidiNoteChange::Insert(notes(67)),
    ];
    doc.edit_midi_notes("chord", &gesture, 8, "add-chord")
        .unwrap();
    doc.edit_midi_notes("chord", &gesture, 8, "add-chord")
        .unwrap();
    assert_eq!(
        doc.musical_arrangement().unwrap().note_ids["chord"].len(),
        3
    );
    doc.undo(9, "undo-chord").unwrap();
    assert!(doc.musical_arrangement().unwrap().note_ids["chord"].is_empty());
    doc.redo(10, "redo-chord").unwrap();
    doc.remove_midi_clip("chord", 11, "remove-region").unwrap();
    assert!(doc.musical_arrangement().unwrap().midi_clips.is_empty());
    assert!(
        doc.edit_midi_notes("chord", &gesture, 12, "edit-hidden")
            .is_err()
    );
    doc.undo(12, "restore-region").unwrap();
    doc.save().unwrap();
    drop(doc);
    let reopened = StudioDocument::open(&path, &work, OpenMode::Ask).unwrap();
    assert_eq!(ids(&reopened), ["keys", "audio-1"]);
    assert_eq!(
        reopened
            .channels()
            .unwrap()
            .iter()
            .find(|c| c.id == "keys")
            .unwrap()
            .name,
        "Electric piano"
    );
    assert_eq!(reopened.workspace_notes().unwrap()[""], "Cues\nVerse II");
    assert_eq!(reopened.workspace_notes().unwrap()["keys"], "Pedal up");
    assert_eq!(
        reopened.musical_arrangement().unwrap().midi_clips[0].notes,
        MidiNoteBatch::Inline {
            notes: vec![notes(60), notes(64), notes(67)]
        }
    );
}
