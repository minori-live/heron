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
fn two_tracks_recover_independently_from_the_same_interrupted_capture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pair.hrs");
    let recovery = dir.path().join("working");
    let mut doc = StudioDocument::create(&path, &recovery).unwrap();
    doc.add_channel("right", "Right", "audio", 0, "right")
        .unwrap();
    doc.save().unwrap();
    let takes = doc
        .reserve_audio_group(
            &[("audio-1".into(), 1), ("right".into(), 1)],
            480,
            48_000,
            "session",
        )
        .unwrap();
    let capture = &takes[0].capture_path;
    assert_eq!(capture, &takes[1].capture_path);
    assert_eq!(takes[0].recording_config(480).unwrap().channels, 2);
    let mut wave =
        bwavfile::WaveWriter::create(capture, audio_import::float_format(48_000, 2)).unwrap();
    wave.write_broadcast_metadata(&audio_import::broadcast_metadata(
        "paired",
        "Heron",
        "2026-12-03",
        "00:00:00",
        480,
        String::new(),
    ))
    .unwrap();
    let mut writer = wave.audio_frame_writer().unwrap();
    writer.write_frames(&[0.5_f32, -0.4, 0.25, -0.2]).unwrap();
    writer.end().unwrap();
    OpenOptions::new()
        .append(true)
        .open(capture)
        .unwrap()
        .write_all(&[1, 2, 3])
        .unwrap();
    let original = fs::read(capture).unwrap();
    drop(doc);

    let mut doc = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
    doc.finish_take(&takes[1].take.id, true).unwrap();
    doc.save().unwrap();
    assert!(!takes[1].path.exists());
    assert_eq!(fs::read(capture).unwrap(), original);
    assert_eq!(doc.pending_takes().unwrap().len(), 1);
    drop(doc);
    let mut doc = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
    doc.finish_take(&takes[0].take.id, true).unwrap();
    let mut reader = bwavfile::WaveReader::open(&takes[0].path).unwrap();
    assert_eq!(
        reader
            .broadcast_extension()
            .unwrap()
            .unwrap()
            .time_reference,
        480
    );
    let mut samples = [0f32; 2];
    reader
        .audio_frame_reader()
        .unwrap()
        .read_frames(&mut samples)
        .unwrap();
    assert_eq!(samples, [0.5, 0.25]);
    doc.save().unwrap();
    assert!(!capture.exists());
    assert_eq!(doc.assets().unwrap().len(), 2);
    assert!(
        doc.clips()
            .unwrap()
            .iter()
            .all(|c| c.placement.start_frame == 480)
    );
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
    assert_eq!(
        doc.midi_take_inventory().unwrap().0,
        std::slice::from_ref(&take)
    );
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
#[test]
fn armed_midi_routes_survive_reopen_and_commit_all_takes_in_one_revision() {
    use heron_dsp_runtime::midi_journal::{
        MidiJournalHeader, MidiJournalRecord, MidiJournalWriter,
    };
    use heron_project_document::MidiTrackInput;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("set.hrs");
    let work = dir.path().join("work");
    let mut doc = StudioDocument::create(&path, &work).unwrap();
    let tracks = vec!["keys".to_string(), "bass".to_string()];
    for (i, id) in tracks.iter().enumerate() {
        doc.add_channel(
            id,
            id,
            "instrument",
            doc.revision().unwrap(),
            &format!("add-{id}"),
        )
        .unwrap();
        let input = MidiTrackInput {
            armed: true,
            port_id: Some(format!("port-{i}")),
            port_name: Some(id.clone()),
            channel: Some(i as u8),
            ..Default::default()
        };
        doc.set_midi_track_input(id, &input, doc.revision().unwrap(), &format!("route-{id}"))
            .unwrap();
    }
    doc.save().unwrap();
    drop(doc);
    let mut doc = StudioDocument::open(&path, &work, OpenMode::Saved).unwrap();
    assert!(doc.track_inputs().unwrap().is_empty());
    let takes = doc.reserve_midi_group(&tracks, 480, "duet").unwrap();
    let ids = takes.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    for (i, t) in takes.iter().enumerate() {
        let config = &t.recording;
        assert_eq!(config.port_id, Some(format!("port-{i}")));
        assert_eq!(config.channel, Some(i as u8));
        let header = MidiJournalHeader {
            source_id: config.source_id.clone(),
            clip_id: config.clip_id.clone(),
            track_id: config.track_id.clone(),
        };
        let mut journal = MidiJournalWriter::create(&config.path, &header).unwrap();
        journal
            .append(&MidiJournalRecord {
                timestamp_micros: 500,
                transport_frame: None,
                transport_tick: Some(505),
                port_key: 0,
                bytes: vec![0x90 | i as u8, 60 + i as u8, 100],
            })
            .unwrap();
        journal.flush().unwrap();
        if i == 0 {
            assert!(doc.finish_midi_group(&ids).is_err());
            assert!(doc.musical_arrangement().unwrap().midi_clips.is_empty());
        }
    }
    let before = doc.revision().unwrap();
    doc.finish_midi_group(&ids).unwrap();
    doc.finish_midi_group(&ids).unwrap();
    assert_eq!(doc.revision().unwrap(), before + 1);
    assert_eq!(doc.musical_arrangement().unwrap().midi_clips.len(), 2);
    let undone = doc.undo(before + 1, "undo-recording").unwrap();
    assert!(doc.musical_arrangement().unwrap().midi_clips.is_empty());
    doc.redo(undone, "redo-recording").unwrap();
    doc.save().unwrap();
    assert!(doc.midi_take_inventory().unwrap().0.is_empty());
    assert!(
        takes
            .iter()
            .all(|t| !std::path::Path::new(&t.recording.path).exists())
    );
}

#[test]
fn recovered_takes_keep_reserved_pcm_precision_and_capture_journals() {
    use heron_project_document::takes::RecordingPrecision::{Pcm16, Pcm24};
    use std::io::{Cursor, Read, Seek, SeekFrom};
    for (depth, bits) in [(Pcm16, 16), (Pcm24, 24)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audio.hrs");
        let recovery = dir.path().join("recovery");
        let doc = StudioDocument::create(&path, &recovery).unwrap();
        let journal = doc
            .reserve_audio_group_with_precision(&[("audio-1".into(), 1)], 0, 48000, depth, "take")
            .unwrap()
            .pop()
            .unwrap();
        let mut writer =
            bwavfile::WaveWriter::create(&journal.path, audio_import::float_format(48000, 1))
                .unwrap();
        writer
            .write_broadcast_metadata(&audio_import::broadcast_metadata(
                &journal.take.id[..32],
                "Heron",
                "2026-01-01",
                "00:00:00",
                480,
                "A=PCM\r\n".into(),
            ))
            .unwrap();
        let mut sink = writer.audio_frame_writer().unwrap();
        sink.write_frames(&[0.25f32, -0.5]).unwrap();
        sink.end().unwrap();
        let capture = fs::read(&journal.path).unwrap();
        drop(doc);
        let mut doc = StudioDocument::open(&path, &recovery, OpenMode::Recover).unwrap();
        doc.finish_take(&journal.take.id, true).unwrap();
        assert_eq!(fs::read(&journal.path).unwrap(), capture);
        let extent = doc.assets().unwrap()[0].extent;
        let mut archive = fs::File::open(&path).unwrap();
        archive.seek(SeekFrom::Start(extent.offset)).unwrap();
        let mut bytes = Vec::new();
        archive.take(extent.length).read_to_end(&mut bytes).unwrap();
        let mut reader = bwavfile::WaveReader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(reader.format().unwrap().bits_per_sample, bits);
        assert_eq!(
            reader
                .broadcast_extension()
                .unwrap()
                .unwrap()
                .time_reference,
            480
        );
        let mut samples = [0f32; 2];
        assert_eq!(
            reader
                .audio_frame_reader()
                .unwrap()
                .read_frames(&mut samples)
                .unwrap(),
            2
        );
        assert!((samples[0] - 0.25).abs() < 0.0001 && (samples[1] + 0.5).abs() < 0.0001);
    }
}
