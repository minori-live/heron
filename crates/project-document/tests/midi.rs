use std::fs;

use heron_dsp_runtime::tempo::{TempoEvent, TimeSignatureEvent};
use heron_project_document::{
    DocumentError, OpenMode, StudioDocument,
    midi::{MidiImport, MidiTrackTarget},
};
use sha2::{Digest, Sha256};

fn smf(format: u16, divisions: u16, tracks: &[&[u8]]) -> Vec<u8> {
    let mut bytes = b"MThd\0\0\0\x06".to_vec();
    bytes.extend(format.to_be_bytes());
    bytes.extend((tracks.len() as u16).to_be_bytes());
    bytes.extend(divisions.to_be_bytes());
    for track in tracks {
        bytes.extend(b"MTrk");
        bytes.extend((track.len() as u32).to_be_bytes());
        bytes.extend(*track);
    }
    bytes
}

fn target(source_track: usize, channel_id: &str) -> MidiTrackTarget {
    MidiTrackTarget {
        source_track,
        channel_id: channel_id.into(),
    }
}

#[test]
fn changing_key_signatures_is_one_undoable_document_edit() {
    use heron_project_document::midi::KeySignature;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("changes.hrs");
    let mut doc = StudioDocument::create(&path, dir.path()).unwrap();
    let original = doc.musical_arrangement().unwrap().key_signature_events;
    let keys = [
        original[0],
        KeySignature {
            tick: 1920,
            fifths: -2,
            minor: true,
        },
    ];
    let rev = doc.replace_key_signatures(&keys, 0, "modulate").unwrap();
    assert_eq!(
        doc.replace_key_signatures(&keys, 0, "modulate").unwrap(),
        rev
    );
    let undo = doc.undo(rev, "undo-key").unwrap();
    assert_eq!(
        doc.musical_arrangement().unwrap().key_signature_events,
        original
    );
    doc.redo(undo, "redo-key").unwrap();
    doc.save().unwrap();
    drop(doc);
    let restored = StudioDocument::open(&path, dir.path(), OpenMode::Ask).unwrap();
    assert_eq!(
        restored.musical_arrangement().unwrap().key_signature_events,
        keys
    );
}

#[test]
fn smf_identity_instrument_ticks_and_tempo_undo_survive_a_single_file_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("timeline.hrs");
    let input = tmp.path().join("original.mid");
    let elsewhere = tmp.path().join("elsewhere.hrs");
    let bytes = smf(
        1,
        480,
        &[
            // 100 BPM, 3/4 and end-of-track.
            &[
                0, 255, 81, 3, 9, 39, 192, 0, 255, 88, 4, 3, 2, 24, 8, 0, 255, 47, 0,
            ],
            // CC 7, C4 note (one quarter), plus an unmodelled text meta event;
            // the latter must still round-trip in the original asset.
            &[
                0, 0xb2, 7, 100, 0, 0x92, 60, 100, 0x83, 0x60, 0x82, 60, 64, 0, 255, 1, 3, b'r',
                b'a', b'w', 0, 255, 47, 0,
            ],
        ],
    );
    fs::write(&input, &bytes).unwrap();
    let mut doc = StudioDocument::create(&path, tmp.path()).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "add")
        .unwrap();
    let mut plan = MidiImport {
        tracks: vec![target(1, "audio-1")],
        start_tick: 1440,
        import_tempo: true,
    };
    assert!(matches!(
        doc.import_midi(&input, &plan, 1, "import"),
        Err(DocumentError::InvalidCommand)
    ));
    assert_eq!(doc.revision().unwrap(), 1);
    assert!(doc.midi_sources().unwrap().is_empty());
    plan.tracks[0] = target(1, "keys");
    assert_eq!(doc.import_midi(&input, &plan, 1, "import").unwrap(), 2);
    assert_eq!(doc.import_midi(&input, &plan, 1, "import").unwrap(), 2);
    let arrangement = doc.musical_arrangement().unwrap();
    assert_eq!(arrangement.tempo_events[0].beats_per_minute, 100.0);
    assert_eq!(
        (
            arrangement.time_signature_events[0].numerator,
            arrangement.time_signature_events[0].denominator
        ),
        (3, 4)
    );
    let clip = &arrangement.midi_clips[0];
    assert_eq!(
        (clip.start_tick, clip.length_ticks, clip.channel_id.as_str()),
        (0, 960, "keys")
    );
    let notes = &clip.notes;
    assert_eq!(
        (
            notes[0].duration_ticks,
            notes[0].channel,
            notes[0].key,
            notes[0].release_velocity
        ),
        (960, 2, 60, 64)
    );
    let events = &clip.events;
    assert_eq!(events[0].kind, "control-change");
    let expected = hex::encode(Sha256::digest(&bytes));
    assert_eq!(doc.midi_sources().unwrap()[0].id, expected);
    assert_eq!(doc.read_midi_source(&expected).unwrap(), bytes);
    doc.undo(2, "undo-import").unwrap();
    let undone = doc.musical_arrangement().unwrap();
    assert!(undone.midi_clips.is_empty());
    assert_eq!(undone.tempo_events[0].beats_per_minute, 120.0);
    doc.redo(3, "redo-import").unwrap();
    assert_eq!(doc.musical_arrangement().unwrap(), arrangement);
    plan.import_tempo = false;
    doc.import_midi(&input, &plan, 4, "place-again").unwrap();
    assert_eq!(doc.midi_sources().unwrap().len(), 1);
    assert_eq!(
        doc.musical_arrangement().unwrap().midi_clips[1].start_tick,
        1440
    );
    doc.replace_tempo_map(
        vec![TempoEvent {
            tick: 0,
            beats_per_minute: 110.0,
        }],
        vec![TimeSignatureEvent {
            tick: 0,
            numerator: 6,
            denominator: 8,
        }],
        5,
        "map",
    )
    .unwrap();
    doc.save_copy(&elsewhere).unwrap();
    drop(doc);
    fs::remove_file(input).unwrap();
    let mut copied = StudioDocument::open(&elsewhere, tmp.path(), OpenMode::Ask).unwrap();
    assert_eq!(copied.read_midi_source(&expected).unwrap(), bytes);
    assert_eq!(
        copied.musical_arrangement().unwrap().time_signature_events[0].denominator,
        8
    );
    copied.undo(6, "undo-map").unwrap();
    assert_eq!(
        copied.musical_arrangement().unwrap().tempo_events[0].beats_per_minute,
        100.0
    );
}

#[test]
fn independent_format_two_sequence_controls_its_tempo_and_invalid_divisions_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sequence.hrs");
    let input = tmp.path().join("sequences.mid");
    let first = &[0, 255, 81, 3, 7, 161, 32, 0, 255, 47, 0];
    let second = &[0, 255, 81, 3, 15, 66, 64, 0, 255, 47, 0];
    fs::write(&input, smf(2, 480, &[first, second])).unwrap();
    let mut doc = StudioDocument::create(&path, tmp.path()).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "channel")
        .unwrap();
    let mut plan = MidiImport {
        tracks: vec![target(0, "keys"), target(1, "keys")],
        start_tick: 0,
        import_tempo: true,
    };
    assert!(matches!(
        doc.import_midi(&input, &plan, 1, "bad"),
        Err(DocumentError::InvalidCommand)
    ));
    plan.tracks.remove(0);
    doc.import_midi(&input, &plan, 1, "sequence").unwrap();
    assert_eq!(
        doc.musical_arrangement().unwrap().tempo_events[0].beats_per_minute,
        60.0
    );
    fs::write(&input, smf(2, 0, &[first, second])).unwrap();
    assert!(matches!(
        doc.import_midi(&input, &plan, 2, "no-clock"),
        Err(DocumentError::InvalidCommand)
    ));
    assert_eq!(doc.revision().unwrap(), 2);
}

#[test]
fn stable_note_edits_and_region_trim_survive_recovery_and_undo() {
    use heron_dsp_runtime::protocol::LiveMidiNote;
    use heron_project_document::midi::{MidiNoteChange, MidiPlacement};

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("edits.hrs");
    let input = tmp.path().join("part.mid");
    let raw = smf(
        0,
        960,
        &[&[0, 0x90, 64, 110, 120, 0x80, 64, 0, 0, 255, 47, 0]],
    );
    fs::write(&input, &raw).unwrap();
    let mut doc = StudioDocument::create(&path, tmp.path()).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "instrument")
        .unwrap();
    doc.add_channel("lead", "Lead", "instrument", 1, "instrument-2")
        .unwrap();
    let plan = MidiImport {
        tracks: vec![target(0, "keys")],
        start_tick: 10,
        import_tempo: false,
    };
    doc.import_midi(&input, &plan, 2, "source").unwrap();
    let music = doc.musical_arrangement().unwrap();
    let clip = music.midi_clips[0].id.clone();
    let imported_note = music.note_ids[&clip][0].clone();
    doc.create_midi_clip("keys", 200, 960, 3, "empty").unwrap();
    assert_eq!(
        doc.musical_arrangement().unwrap().clip_names["empty"],
        "MIDI Clip 2"
    );
    doc.save().unwrap();
    let new_note = LiveMidiNote {
        start_tick: 30,
        duration_ticks: 120,
        channel: 1,
        key: 62,
        velocity: 100,
        release_velocity: 4,
    };
    doc.edit_midi_note(
        &clip,
        &MidiNoteChange::Insert(new_note.clone()),
        4,
        "second",
    )
    .unwrap();
    let changed = LiveMidiNote {
        start_tick: 60,
        key: 67,
        ..new_note.clone()
    };
    let replace = MidiNoteChange::Replace {
        id: imported_note.clone(),
        note: changed.clone(),
    };
    doc.edit_midi_note(&clip, &replace, 5, "move-note").unwrap();
    doc.edit_midi_note(&clip, &replace, 5, "move-note").unwrap();
    let music = doc.musical_arrangement().unwrap();
    assert_eq!(
        music.note_ids[&clip],
        ["edit/second", imported_note.as_str()]
    );
    let p = MidiPlacement {
        start_tick: 480,
        source_offset_ticks: 24,
        length_ticks: 80,
        channel_id: "lead".into(),
    };
    doc.set_midi_placement(&clip, &p, 6, "trim").unwrap();
    assert!(matches!(
        doc.set_midi_placement(
            &clip,
            &MidiPlacement {
                channel_id: "audio-1".into(),
                ..p.clone()
            },
            7,
            "wrong-target"
        ),
        Err(DocumentError::InvalidCommand)
    ));
    doc.edit_midi_note(
        &clip,
        &MidiNoteChange::Delete {
            id: imported_note.clone(),
        },
        7,
        "delete",
    )
    .unwrap();
    assert!(matches!(
        doc.edit_midi_note(&clip, &replace, 8, "missing-note"),
        Err(DocumentError::InvalidCommand)
    ));
    drop(doc);
    assert!(matches!(
        StudioDocument::open(&path, tmp.path(), OpenMode::Ask),
        Err(DocumentError::RecoveryAvailable)
    ));
    let mut doc = StudioDocument::open(&path, tmp.path(), OpenMode::Recover).unwrap();
    let edited = doc.musical_arrangement().unwrap();
    let region = edited.midi_clips.iter().find(|c| c.id == clip).unwrap();
    assert_eq!(
        (
            &region.channel_id,
            region.start_tick,
            region.source_offset_ticks,
            region.length_ticks
        ),
        (&p.channel_id, 480, 24, 80)
    );
    assert_eq!(edited.note_ids[&clip], ["edit/second"]);
    doc.undo(8, "restore-note").unwrap();
    doc.undo(9, "restore-placement").unwrap();
    let restored = doc.musical_arrangement().unwrap();
    let original = restored.midi_clips.iter().find(|c| c.id == clip).unwrap();
    assert_eq!(
        (
            original.channel_id.as_str(),
            original.source_offset_ticks,
            original.start_tick
        ),
        ("keys", 0, 10)
    );
    let notes = &original.notes;
    assert_eq!(notes, &[new_note, changed]);
    assert_eq!(
        restored.note_ids[&clip],
        ["edit/second", imported_note.as_str()]
    );
    doc.redo(10, "redo-placement").unwrap();
    doc.redo(11, "redo-delete").unwrap();
    assert_eq!(doc.musical_arrangement().unwrap(), edited);
    assert_eq!(
        doc.read_midi_source(&hex::encode(Sha256::digest(&raw)))
            .unwrap(),
        raw
    );
    doc.save().unwrap();
    drop(doc);
    let reopened = StudioDocument::open(&path, tmp.path(), OpenMode::Ask).unwrap();
    assert_eq!(reopened.musical_arrangement().unwrap(), edited);
}

#[test]
fn split_midi_regions_is_atomic_and_preserves_edited_sources_across_undo_redo() {
    use heron_project_document::midi::{MidiNoteChange, MidiPlacement};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("split.hrs");
    let file = tmp.path().join("part.mid");
    fs::write(
        &file,
        smf(
            0,
            960,
            &[&[
                0, 0xb0, 7, 100, 0, 0x90, 60, 80, 0x87, 0x40, 0x80, 60, 0, 0, 255, 47, 0,
            ]],
        ),
    )
    .unwrap();
    let mut doc = StudioDocument::create(&path, tmp.path()).unwrap();
    doc.add_channel("keys", "Keys", "instrument", 0, "keys")
        .unwrap();
    doc.add_channel("lead", "Lead", "instrument", 1, "lead")
        .unwrap();
    doc.import_midi(
        &file,
        &MidiImport {
            tracks: vec![target(0, "keys")],
            start_tick: 0,
            import_tempo: false,
        },
        2,
        "take",
    )
    .unwrap();
    doc.set_midi_placement(
        "take/0",
        &MidiPlacement {
            channel_id: "keys".into(),
            start_tick: 120,
            source_offset_ticks: 90,
            length_ticks: 720,
        },
        3,
        "trim",
    )
    .unwrap();
    doc.create_midi_clip("lead", 240, 960, 4, "other").unwrap();
    let before = doc.musical_arrangement().unwrap();
    let selected = ["take/0".to_owned(), "other".to_owned()];
    // The first region could be cut, but the second starts exactly at this tick.
    assert!(matches!(
        doc.split_midi_regions(&selected, 240, 5, "bad"),
        Err(DocumentError::InvalidCommand)
    ));
    assert_eq!(doc.musical_arrangement().unwrap(), before);
    assert_eq!(doc.split_midi_regions(&selected, 480, 5, "cut").unwrap(), 6);
    assert_eq!(doc.split_midi_regions(&selected, 480, 5, "cut").unwrap(), 6);
    let split = doc.musical_arrangement().unwrap();
    let placements: Vec<_> = split
        .midi_clips
        .iter()
        .map(|c| {
            (
                c.channel_id.as_str(),
                c.start_tick,
                c.source_offset_ticks,
                c.length_ticks,
            )
        })
        .collect();
    assert_eq!(
        placements,
        [
            ("keys", 120, 90, 360),
            ("lead", 240, 0, 240),
            ("keys", 480, 450, 360),
            ("lead", 480, 240, 720),
        ]
    );
    assert_eq!(split.midi_clips[2].events, before.midi_clips[0].events);
    assert_eq!(split.midi_clips[2].notes, before.midi_clips[0].notes);
    doc.undo(6, "undo").unwrap();
    assert_eq!(doc.musical_arrangement().unwrap(), before);
    doc.redo(7, "redo").unwrap();
    assert_eq!(doc.musical_arrangement().unwrap(), split);
    let right = &split.midi_clips[2].id;
    doc.edit_midi_note(
        right,
        &MidiNoteChange::Delete {
            id: split.note_ids[right][0].clone(),
        },
        8,
        "edit-right",
    )
    .unwrap();
    doc.save().unwrap();
    drop(doc);
    let reopened = StudioDocument::open(&path, tmp.path(), OpenMode::Saved).unwrap();
    let saved = reopened.musical_arrangement().unwrap();
    assert!(saved.note_ids[right].is_empty());
    assert_eq!(saved.midi_clips[0], split.midi_clips[0]);
}

#[test]
fn mapped_midi_import_tracks_rollback_replay_and_reuse_embedded_source() {
    use heron_project_document::midi::{MidiImportSource, MidiPlacement};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("map.hrs");
    let file = tmp.path().join("Keys.mid");
    fs::write(
        &file,
        smf(
            1,
            480,
            &[
                &[
                    0, 0xff, 3, 4, b'K', b'e', b'y', b's', 0, 0x90, 60, 100, 0x83, 0x60, 0x80, 60,
                    32, 0, 0xff, 0x2f, 0,
                ],
                &[0, 0x90, 64, 110, 0x83, 0x60, 0x80, 64, 48, 0, 0xff, 0x2f, 0],
            ],
        ),
    )
    .unwrap();
    let mut doc = StudioDocument::create(&path, tmp.path()).unwrap();
    let source = MidiImportSource::File(file.clone());
    let channels = vec![
        heron_project_document::midi::NewMidiChannel {
            id: "part1".into(),
            name: "Right".into(),
            instrument: Some(heron_project_document::studio_plugins::PluginSlot {
                id: "piano".into(),
                channel: "part1".into(),
                name: "Piano".into(),
                slot: 0,
                instrument: true,
                locator: heron_dsp_runtime::protocol::PluginLocator {
                    format: heron_dsp_runtime::protocol::PluginFormat::Vst3,
                    artifact_path: "Piano.vst3".into(),
                    native_id: "piano".into(),
                },
                builtin: None,
                ara_factory_class_id: None,
                audio: Default::default(),
            }),
        },
        heron_project_document::midi::NewMidiChannel {
            id: "part2".into(),
            name: "Left".into(),
            instrument: None,
        },
    ];
    let plan = MidiImport {
        tracks: vec![target(0, "part1"), target(1, "part2")],
        start_tick: 480,
        import_tempo: false,
    };
    let mut invalid = plan.clone();
    invalid.tracks[1].source_track = 5;
    assert!(
        doc.import_mapped_midi(&source, &invalid, &channels, 0, "invalid")
            .is_err()
    );
    assert!(!doc.channels().unwrap().iter().any(|c| c.id == "part1"));
    doc.import_mapped_midi(&source, &plan, &channels, 0, "map")
        .unwrap();
    doc.import_mapped_midi(&source, &plan, &channels, 0, "map")
        .unwrap();
    let imported = doc.musical_arrangement().unwrap();
    assert_eq!(
        doc.timeline_channel_ids().unwrap(),
        ["part1", "audio-1", "part2"]
    );
    assert_eq!(imported.midi_clips.len(), 2);
    assert_eq!(imported.clip_names["map/0"], "Keys");
    assert_eq!(imported.clip_names["map/1"], "MIDI Track 2");
    assert!(doc.plugins().unwrap().iter().any(|p| p.slot.id == "piano"));
    doc.undo(1, "undo-map").unwrap();
    assert_eq!(doc.timeline_channel_ids().unwrap(), ["audio-1"]);
    assert!(!doc.plugins().unwrap().iter().any(|p| p.slot.id == "piano"));
    assert!(doc.musical_arrangement().unwrap().midi_clips.is_empty());
    assert!(
        !doc.channels()
            .unwrap()
            .iter()
            .any(|c| c.id == "part1" || c.id == "part2")
    );
    doc.redo(2, "redo-map").unwrap();
    assert_eq!(
        doc.timeline_channel_ids().unwrap(),
        ["part1", "audio-1", "part2"]
    );
    assert!(doc.plugins().unwrap().iter().any(|p| p.slot.id == "piano"));
    fs::remove_file(&file).unwrap();
    let saved = doc.midi_sources().unwrap().pop().unwrap();
    doc.import_mapped_midi(&MidiImportSource::Embedded(saved), &plan, &[], 3, "repeat")
        .unwrap();
    let clip = doc
        .musical_arrangement()
        .unwrap()
        .midi_clips
        .into_iter()
        .find(|c| c.id == "repeat/0")
        .unwrap();
    let half = clip.length_ticks / 2;
    let right = MidiPlacement {
        channel_id: clip.channel_id.clone(),
        start_tick: clip.start_tick + half,
        source_offset_ticks: half,
        length_ticks: clip.length_ticks - half,
    };
    doc.split_midi_regions(std::slice::from_ref(&clip.id), right.start_tick, 4, "split")
        .unwrap();
    let graph = doc.musical_arrangement().unwrap();
    assert_eq!(graph.clip_names[&clip.id], "Keys");
    assert_eq!(graph.clip_names["split"], "Keys");
    assert_eq!(
        graph
            .midi_clips
            .iter()
            .find(|c| c.id == clip.id)
            .unwrap()
            .length_ticks,
        half
    );
    assert_eq!(
        graph
            .midi_clips
            .iter()
            .find(|c| c.id == "split")
            .unwrap()
            .source_offset_ticks,
        half
    );
    doc.undo(5, "undo-split").unwrap();
    assert_eq!(
        doc.musical_arrangement()
            .unwrap()
            .midi_clips
            .iter()
            .find(|c| c.id == clip.id),
        Some(&clip)
    );
    doc.copy_midi_region(&clip, &right, 6, "duplicate").unwrap();
    doc.save().unwrap();
    drop(doc);
    let reopened = StudioDocument::open(&path, tmp.path(), OpenMode::Saved).unwrap();
    let names = reopened.musical_arrangement().unwrap().clip_names;
    assert_eq!(names["duplicate"], "Keys");
    assert!(!names.contains_key("split"));
}
