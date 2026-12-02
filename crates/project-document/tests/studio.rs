use std::fs;

use heron_project_container::SavedProject;
use heron_project_document::{DocumentError, OpenMode, StudioDocument};

#[test]
fn edit_retry_undo_and_import_survive_a_one_file_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.hrs");
    let recovery = dir.path().join("recovery");
    let mut doc = StudioDocument::create(&path, &recovery).unwrap();
    let revision = doc.set_gain("audio-1", -9.0, 0, "gesture").unwrap();
    assert_eq!(
        doc.set_gain("audio-1", -9.0, 0, "gesture").unwrap(),
        revision
    );
    assert!(matches!(
        doc.set_gain("audio-1", -8.0, 0, "gesture"),
        Err(DocumentError::OperationMismatch)
    ));
    assert!(matches!(
        doc.set_gain("master", -8.0, 0, "stale"),
        Err(DocumentError::Conflict)
    ));
    let undone = doc.undo(revision, "undo").unwrap();
    assert_eq!(doc.channels().unwrap()[0].gain_db, 0.0);
    let redone = doc.redo(undone, "redo").unwrap();
    let mut media = std::io::Cursor::new(Vec::new());
    let wav =
        bwavfile::WaveWriter::new(&mut media, bwavfile::WaveFmt::new_pcm_mono(48000, 16)).unwrap();
    let mut frames = wav.audio_frame_writer().unwrap();
    frames.write_frames(&[0i16, 1024, -2048]).unwrap();
    frames.end().unwrap();
    let first = doc
        .import_canonical([7; 32], "original", &mut media, redone, "import")
        .unwrap();
    let duplicate = doc
        .import_canonical(
            [7; 32],
            "second name",
            std::io::empty(),
            redone + 1,
            "reuse",
        )
        .unwrap();
    assert_eq!(first, duplicate);
    assert!(
        doc.place_audio(
            &first.id,
            "master",
            0,
            doc.revision().unwrap(),
            "invalid-place"
        )
        .is_err()
    );
    assert_eq!(doc.assets().unwrap().len(), 1);
    doc.place_audio(
        &first.id,
        "audio-1",
        48000,
        doc.revision().unwrap(),
        "place",
    )
    .unwrap();
    let undo_place = doc.undo(doc.revision().unwrap(), "undo-place").unwrap();
    assert!(doc.clips().unwrap().is_empty());
    assert_eq!(doc.assets().unwrap().len(), 1);
    let undo_import = doc.undo(undo_place, "undo-import").unwrap();
    assert!(doc.assets().unwrap().is_empty());
    let redo_import = doc.redo(undo_import, "redo-import").unwrap();
    doc.redo(redo_import, "redo-place").unwrap();
    let mut region = doc.clips().unwrap().remove(0).placement;
    region.source_offset = 1;
    region.length = 2;
    region.fade_out = 1;
    let before = doc.revision().unwrap();
    let edited = doc
        .edit_audio_region("place", &region, before, "trim")
        .unwrap();
    assert_eq!(
        doc.edit_audio_region("place", &region, before, "trim")
            .unwrap(),
        edited
    );
    let mut outside = region.clone();
    outside.length = 3;
    assert!(matches!(
        doc.edit_audio_region("place", &outside, edited, "past-end"),
        Err(DocumentError::InvalidCommand)
    ));
    let cut = doc
        .split_audio_region("place", 48001, edited, "split")
        .unwrap();
    assert_eq!(
        doc.split_audio_region("place", 48001, edited, "split")
            .unwrap(),
        cut
    );
    let pieces = doc.clips().unwrap();
    assert_eq!(pieces.len(), 2);
    assert_eq!(
        (
            pieces[0].placement.source_offset,
            pieces[1].placement.source_offset
        ),
        (1, 2)
    );
    assert_eq!(pieces[1].placement.fade_out, 1);
    let restored = doc.undo(cut, "undo-split").unwrap();
    assert_eq!(doc.clips().unwrap()[0].placement, region);
    assert_eq!(doc.clips().unwrap().len(), 1);
    let split_again = doc.redo(restored, "redo-split").unwrap();
    assert_eq!(doc.clips().unwrap(), pieces);
    let restored = doc.undo(split_again, "unsplit-before-remove").unwrap();
    let removed = doc
        .remove_audio_region("place", restored, "remove")
        .unwrap();
    assert!(doc.clips().unwrap().is_empty());
    doc.undo(removed, "restore-region").unwrap();
    doc.save().unwrap();
    let copy = dir.path().join("portable.heron");
    fs::copy(&path, &copy).unwrap();
    let restored =
        StudioDocument::open(&copy, &dir.path().join("other-install"), OpenMode::Ask).unwrap();
    assert_eq!(restored.channels().unwrap()[0].gain_db, -9.0);
    assert_eq!(restored.assets().unwrap(), std::slice::from_ref(&first));
    let mut output = Vec::new();
    SavedProject::open(&copy)
        .unwrap()
        .copy_asset(first.extent, &mut output)
        .unwrap();
    assert_eq!(output, media.into_inner());
    assert_eq!(restored.clips().unwrap()[0].placement, region);
}

#[test]
fn mixer_edits_use_stored_routes_and_leave_clean_documents_clean_on_replay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.hrs");
    let recovery = dir.path().join("recovery");
    let mut doc = StudioDocument::create(&path, &recovery).unwrap();
    assert!(matches!(
        doc.set_gain("missing", 0.0, 0, "unknown"),
        Err(DocumentError::InvalidCommand)
    ));
    assert!(!doc.is_dirty());
    let mut revision = doc
        .add_channel("vocal", "Vocals", "audio", 0, "vocal")
        .unwrap();
    revision = doc
        .add_channel("bus", "Reverb", "aux", revision, "bus")
        .unwrap();
    revision = doc
        .add_channel("aux-2", "Foldback", "aux", revision, "aux")
        .unwrap();
    revision = doc
        .set_output("vocal", "bus", revision, "vocal-route")
        .unwrap();
    revision = doc
        .set_output("bus", "aux-2", revision, "bus-route")
        .unwrap();
    assert!(matches!(
        doc.set_output("aux-2", "bus", revision, "cycle"),
        Err(DocumentError::InvalidCommand)
    ));
    revision = doc.set_pan("vocal", -0.75, revision, "pan").unwrap();
    revision = doc.set_muted("vocal", true, revision, "mute").unwrap();
    revision = doc.set_soloed("vocal", true, revision, "solo").unwrap();
    let generation = doc.save().unwrap();
    assert_eq!(
        doc.add_channel("vocal", "Vocals", "audio", 0, "vocal")
            .unwrap(),
        1
    );
    assert!(!doc.is_dirty());
    assert_eq!(doc.save().unwrap(), generation);
    let undo = doc.undo(revision, "undo-solo").unwrap();
    let copy = dir.path().join("mix-copy.hrs");
    doc.save_copy(&copy).unwrap();
    assert!(doc.is_dirty());
    assert!(doc.save_copy(&copy).is_err());
    doc.discard().unwrap();
    let original = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
    let copied = StudioDocument::open(&copy, &recovery, OpenMode::Ask).unwrap();
    assert!(fs::metadata(&copy).unwrap().len() < fs::metadata(&path).unwrap().len());
    assert_eq!(copied.revision().unwrap(), undo);
    let vocal = |doc: &StudioDocument| {
        doc.channels()
            .unwrap()
            .into_iter()
            .find(|c| c.id == "vocal")
            .unwrap()
    };
    let saved = vocal(&original);
    assert_eq!(saved.output_id.as_deref(), Some("bus"));
    assert!(saved.muted && saved.soloed);
    assert_eq!(saved.pan, -0.75);
    assert!(!vocal(&copied).soloed);
    assert_eq!(original.operation_revision("cycle").unwrap(), None);
}

#[test]
fn sends_share_cycle_validation_with_outputs_and_restore_their_settings_on_undo() {
    use heron_dsp_runtime::protocol::LiveMixerSendTap;
    use heron_project_document::{SendSettings, StudioSend};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sends.hrs");
    let recovery = dir.path().join("work");
    let mut doc = StudioDocument::create(&path, &recovery).unwrap();
    doc.add_channel("a", "Aux A", "aux", 0, "a").unwrap();
    doc.add_channel("b", "Aux B", "aux", 1, "b").unwrap();
    let send = StudioSend {
        id: "ab".into(),
        source: "a".into(),
        target: "b".into(),
        settings: SendSettings {
            tap: LiveMixerSendTap::Pre,
            enabled: true,
            level_db: -6.,
        },
    };
    doc.add_send(&send, 2, "add").unwrap();
    assert!(matches!(
        doc.set_output("b", "a", 3, "cycle"),
        Err(DocumentError::InvalidCommand)
    ));
    let reverse = StudioSend {
        id: "ba".into(),
        source: "b".into(),
        target: "a".into(),
        ..send.clone()
    };
    assert!(matches!(
        doc.add_send(&reverse, 3, "feedback"),
        Err(DocumentError::InvalidCommand)
    ));
    let mut settings = send.settings.clone();
    settings.enabled = false;
    settings.level_db = -14.;
    settings.tap = LiveMixerSendTap::PostPan;
    doc.set_send("ab", Some(&settings), 3, "adjust").unwrap();
    doc.set_send("ab", None, 4, "remove").unwrap();
    doc.undo(5, "restore").unwrap();
    assert_eq!(doc.sends().unwrap()[0].settings, settings);
    doc.undo(6, "restore-settings").unwrap();
    doc.save().unwrap();
    drop(doc);
    let reopened = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
    assert_eq!(reopened.sends().unwrap(), vec![send]);
}

#[test]
fn choose_recovery_or_discard_without_changing_last_saved_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recover.hrs");
    let recovery = dir.path().join("recovery");
    let mut doc = StudioDocument::create(&path, &recovery).unwrap();
    doc.set_gain("master", -6.0, 0, "first").unwrap();
    drop(doc);
    assert!(matches!(
        StudioDocument::open(&path, &recovery, OpenMode::Ask),
        Err(DocumentError::RecoveryAvailable)
    ));
    let mut recovered = StudioDocument::open(&path, &recovery, OpenMode::Recover).unwrap();
    assert_eq!(recovered.revision().unwrap(), 1);
    recovered.save().unwrap();
    recovered.set_gain("master", 2.0, 1, "later").unwrap();
    recovered.discard().unwrap();
    let restored = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
    let master = restored
        .channels()
        .unwrap()
        .into_iter()
        .find(|c| c.id == "master")
        .unwrap();
    assert_eq!(master.gain_db, -6.0);
}
