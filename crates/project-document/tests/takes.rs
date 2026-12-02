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
    document.discard().unwrap();
    let mut reopened = StudioDocument::open(&path, &recovery, OpenMode::Ask).unwrap();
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
    let copy = dir.path().join("portable.hrs");
    recovered.save_copy(&copy).unwrap();
    let copy =
        StudioDocument::open(&copy, &dir.path().join("second-install"), OpenMode::Ask).unwrap();
    assert_eq!(copy.clips().unwrap().len(), 1);
    assert_eq!(copy.assets().unwrap()[0].frame_count, 2);
}
