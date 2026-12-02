use heron_project_container::{ProjectWriter, SavedProject};
use heron_project_document::{DocumentError, OpenMode, StudioDocument};
use heron_project_storage::ProjectStorage;
use std::fs::{self, File};
use std::io::{Seek, Write};

#[test]
fn version_one_studio_gains_native_tables_without_rewriting_its_saved_generation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v1.hrs");
    let work = dir.path().join("work");
    let mut doc = StudioDocument::create(&path, &work).unwrap();
    doc.set_gain("audio-1", -8., 0, "gain").unwrap();
    doc.save().unwrap();
    drop(doc);
    let image = dir.path().join("archive.db");
    SavedProject::open(&path)
        .unwrap()
        .copy_snapshot(File::create(&image).unwrap())
        .unwrap();
    let mut db = ProjectStorage::open_working(&image).unwrap();
    let schema = db.schema_transaction().unwrap();
    schema.connection().execute("DROP TABLE studio_plugin_chunk; DROP TABLE studio_plugin; DROP TABLE mixer_send; DROP TABLE audio_clip_region; UPDATE studio SET format_version=1").unwrap();
    schema.commit().unwrap();
    let mut snapshot = tempfile::tempfile().unwrap();
    db.snapshot_to(&mut snapshot).unwrap();
    snapshot.rewind().unwrap();
    let mut writer = ProjectWriter::open(&path).unwrap();
    writer.publish(writer.generation(), snapshot).unwrap();
    drop(writer);
    let original = fs::read(&path).unwrap();
    let mut upgraded = StudioDocument::open(&path, &work, OpenMode::Ask).unwrap();
    assert!(upgraded.plugins().unwrap().is_empty());
    assert!(upgraded.sends().unwrap().is_empty());
    assert_eq!(upgraded.channels().unwrap()[0].gain_db, -8.);
    assert_eq!(upgraded.revision().unwrap(), 1);
    assert_eq!(fs::read(&path).unwrap(), original);
    upgraded.set_pan("audio-1", 0.5, 1, "pan").unwrap();
    upgraded.save().unwrap();
    drop(upgraded);
    assert_eq!(
        StudioDocument::open(&path, &work, OpenMode::Ask)
            .unwrap()
            .channels()
            .unwrap()[0]
            .pan,
        0.5
    );
}

#[test]
fn electron_archives_receive_a_format_error_before_recovery_is_touched() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("older.heron");
    let mut archive = File::create(&file).unwrap();
    archive.write_all(b"/PG_VERSION\0").unwrap();
    archive.seek(std::io::SeekFrom::Start(257)).unwrap();
    archive.write_all(b"ustar\0").unwrap();
    archive.set_len(10_240).unwrap();
    drop(archive);
    let root = dir.path().join("work");
    let bytes = fs::read(&file).unwrap();
    assert!(matches!(
        StudioDocument::open(&file, &root, OpenMode::Saved),
        Err(DocumentError::LegacyArchive)
    ));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert!(!root.exists());
}
