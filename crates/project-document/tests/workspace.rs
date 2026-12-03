use heron_dsp_runtime::protocol::{LiveMidiNote, MidiNoteBatch};
use heron_project_document::{OpenMode, StudioDocument, midi::MidiNoteChange};

#[test]
fn new_arrangement_tracks_keep_their_tie_order_across_undo_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Order.hrs");
    let mut doc = StudioDocument::create(&path, temp.path()).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "instrument-one")
        .unwrap();
    assert_eq!(doc.timeline_channel_ids().unwrap(), ["keys", "audio-1"]);
    doc.add_channel("vocal", "Vocal", "audio", 1, "audio-two")
        .unwrap();
    doc.add_channel("bass", "Bass", "instrument", 2, "instrument-two")
        .unwrap();
    doc.add_channel("bass", "Bass", "instrument", 2, "instrument-two")
        .unwrap();
    let order = doc.timeline_channel_ids().unwrap();
    assert_eq!(&order[..2], ["keys", "audio-1"]);
    let mut tied = order[2..].to_vec();
    tied.sort();
    assert_eq!(tied, ["bass", "vocal"]);
    let mixer_order = doc
        .channels()
        .unwrap()
        .into_iter()
        .filter(|ch| ch.kind == "audio" || (ch.kind == "instrument" && ch.id != "metronome"))
        .map(|ch| ch.id)
        .collect::<Vec<_>>();
    assert_eq!(mixer_order, ["audio-1", "keys", "vocal", "bass"]);
    doc.undo(3, "undo-create").unwrap();
    assert_eq!(
        doc.timeline_channel_ids().unwrap(),
        ["keys", "audio-1", "vocal"]
    );
    doc.redo(4, "redo-create").unwrap();
    assert_eq!(doc.timeline_channel_ids().unwrap(), order);
    doc.save().unwrap();
    drop(doc);
    let reopened = StudioDocument::open(&path, temp.path(), OpenMode::Saved).unwrap();
    assert_eq!(reopened.timeline_channel_ids().unwrap(), order);
}

#[test]
fn track_order_notes_and_region_gestures_survive_undo_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Composition.hrs");
    let work = temp.path().join("work");
    let mut doc = StudioDocument::create(&path, &work).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "track")
        .unwrap();
    let ids = |doc: &StudioDocument| doc.timeline_channel_ids().unwrap();
    assert_eq!(ids(&doc), ["keys", "audio-1"]);
    doc.move_track("keys", 1, 1, "reorder").unwrap();
    doc.move_track("keys", 1, 1, "reorder").unwrap();
    assert_eq!(ids(&doc), ["audio-1", "keys"]);
    doc.undo(2, "undo-order").unwrap();
    assert_eq!(ids(&doc), ["keys", "audio-1"]);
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
    assert_eq!(ids(&reopened), ["audio-1", "keys"]);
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
