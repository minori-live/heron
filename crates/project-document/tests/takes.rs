use heron_project_document::{OpenMode, StudioDocument, audio_import};
use std::fs::{self, OpenOptions};
use std::io::Write;

#[test]
fn recover_an_interrupted_take_even_after_discarding_project_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("record.hrs");
    let recovery = dir.path().join("recovery");
    let mut document = StudioDocument::create(&path, &recovery).unwrap();
    let journal = document
        .reserve_take("audio-1", 480, 48000, 2, "capture")
        .unwrap();
    let cfg = journal.recording_config(480).unwrap();
    assert_eq!(cfg.channels, 2);
    let writer =
        bwavfile::WaveWriter::create(&journal.path, audio_import::float_format(48000, 2)).unwrap();
    let mut audio = writer.audio_frame_writer().unwrap();
    audio.write_frames(&[0.25f32, -0.25, 0.5, -0.5]).unwrap();
    audio.end().unwrap();
    OpenOptions::new()
        .append(true)
        .open(&journal.path)
        .unwrap()
        .write_all(&[0xff])
        .unwrap();
    let capture = fs::read(&journal.path).unwrap();
    document.set_muted("audio-1", true, 0, "mute").unwrap();
    let other = document
        .reserve_take("audio-1", 0, 48000, 1, "unreadable-journal")
        .unwrap();
    fs::write(other.path.with_file_name("take.msgpack"), [0xc1]).unwrap();
    fs::write(&other.path, b"unrecovered capture").unwrap();
    document.discard().unwrap();
    let mut reopened = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
    assert_eq!(reopened.take_inventory().unwrap().1[0].id, other.take.id);
    assert_eq!(
        reopened.pending_takes().unwrap(),
        std::slice::from_ref(&journal)
    );
    reopened.finish_take(&journal.take.id, true).unwrap();
    reopened.finish_take(&journal.take.id, true).unwrap();
    assert_eq!(reopened.clips().unwrap()[0].placement.start_frame, 480);
    assert_eq!(reopened.assets().unwrap()[0].frame_count, 2);
    assert_eq!(fs::read(&journal.path).unwrap(), capture);
    drop(reopened);
    let mut recovered = StudioDocument::open(&path, &recovery, OpenMode::Recover).unwrap();
    recovered.save().unwrap();
    assert!(recovered.pending_takes().unwrap().is_empty());
    assert!(!journal.path.exists());
    assert_eq!(fs::read(other.path).unwrap(), b"unrecovered capture");
    let copy = dir.path().join("portable.hrs");
    recovered.save_copy(&copy).unwrap();
    let copy =
        StudioDocument::open(&copy, &dir.path().join("second-install"), OpenMode::Ask).unwrap();
    assert_eq!(copy.clips().unwrap().len(), 1);
    assert_eq!(copy.assets().unwrap()[0].frame_count, 2);
}
#[test]
fn interrupted_midi_capture_recovers_notes_and_controls_in_a_single_undoable_region() {
    use heron_dsp_runtime::{
        midi_journal::{MidiJournalHeader, MidiJournalRecord, MidiJournalWriter},
        protocol::{MidiEventBatch, MidiNoteBatch},
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.hrs");
    let recovery = dir.path().join("recovery");
    let mut doc = StudioDocument::create(&path, &recovery).unwrap();
    doc.add_channel(
        "keys",
        "Keys",
        "instrument",
        doc.revision().unwrap(),
        "add-keys",
    )
    .unwrap();
    doc.save().unwrap();
    let take = doc.reserve_midi_take("keys", 960, "record-keys").unwrap();
    let cfg = &take.recording;
    let mut writer = MidiJournalWriter::create(
        &cfg.path,
        &MidiJournalHeader {
            source_id: cfg.source_id.clone(),
            clip_id: cfg.clip_id.clone(),
            track_id: cfg.track_id.clone(),
        },
    )
    .unwrap();
    for (tick, bytes) in [
        (1080, vec![0x93, 60, 100]),
        (1090, vec![0xb3, 64, 127]),
        (1320, vec![0x83, 60, 50]),
    ] {
        writer
            .append(&MidiJournalRecord {
                timestamp_micros: tick * 500,
                transport_frame: None,
                transport_tick: Some(tick),
                port_key: 12,
                bytes,
            })
            .unwrap();
    }
    writer.flush().unwrap();
    drop(writer);
    fs::OpenOptions::new()
        .append(true)
        .open(&cfg.path)
        .unwrap()
        .write_all(&[16, 0, 0])
        .unwrap();
    let captured = fs::read(&cfg.path).unwrap();
    drop(doc);
    let mut doc = StudioDocument::open(&path, &recovery, OpenMode::Saved).unwrap();
    assert_eq!(doc.midi_take_inventory().unwrap().0, [take.clone()]);
    doc.finish_midi_take(&take.id).unwrap();
    let revision = doc.revision().unwrap();
    doc.finish_midi_take(&take.id).unwrap();
    assert_eq!(revision, doc.revision().unwrap());
    let clips = doc.musical_arrangement().unwrap().midi_clips;
    let clip = &clips[0];
    assert_eq!(
        (
            &clip.id,
            &clip.channel_id,
            clip.start_tick,
            clip.length_ticks
        ),
        (&cfg.clip_id, &cfg.track_id, 960, 360)
    );
    let MidiNoteBatch::Inline { notes } = &clip.notes else {
        panic!()
    };
    assert_eq!(
        (
            notes[0].start_tick,
            notes[0].duration_ticks,
            notes[0].channel,
            notes[0].release_velocity
        ),
        (120, 240, 3, 50)
    );
    let MidiEventBatch::Inline { events } = &clip.events else {
        panic!()
    };
    assert_eq!(
        (events[0].tick, events[0].kind.as_str()),
        (130, "control-change")
    );
    let undone = doc.undo(revision, "undo-take").unwrap();
    assert!(doc.musical_arrangement().unwrap().midi_clips.is_empty());
    doc.redo(undone, "redo-take").unwrap();
    doc.save().unwrap();
    assert!(doc.midi_take_inventory().unwrap().0.is_empty());
    drop(doc);
    let reopened = StudioDocument::open(&path, &dir.path().join("fresh"), OpenMode::Saved).unwrap();
    assert_eq!(reopened.musical_arrangement().unwrap().midi_clips, clips);
    let mut bytes = vec![];
    reopened
        .copy_midi_source(&reopened.midi_sources().unwrap()[0].id, &mut bytes)
        .unwrap();
    assert_eq!(bytes, captured);
}
