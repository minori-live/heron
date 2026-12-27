use heron_project_container::{ProjectWriter, SavedProject};
use heron_project_document::{DocumentError, OpenMode, StudioDocument, live::LiveDocument};
use heron_project_storage::ProjectStorage;
use std::fs::{self, File};
use std::io::Seek;

#[test]
fn unsupported_live_version_leaves_the_saved_project_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("show.hrl");
    let work = dir.path().join("work");
    LiveDocument::create(&path, &work)
        .unwrap()
        .discard()
        .unwrap();
    let image = dir.path().join("copy.db");
    fs::copy(&path, &image).unwrap();
    let mut db = ProjectStorage::open_working(&image).unwrap();
    let schema = db.schema_transaction().unwrap();
    schema
        .connection()
        .execute("UPDATE live_document SET format_version=4")
        .unwrap();
    schema.commit().unwrap();
    db.snapshot_to(File::create(&path).unwrap()).unwrap();
    let original = fs::read(&path).unwrap();
    assert!(matches!(
        LiveDocument::open(&path, &work, OpenMode::Saved),
        Err(DocumentError::UnsupportedVersion(4))
    ));
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn unsupported_studio_version_leaves_the_saved_project_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.hrs");
    let work = dir.path().join("work");
    StudioDocument::create(&path, &work)
        .unwrap()
        .discard()
        .unwrap();
    let image = dir.path().join("copy.db");
    SavedProject::open(&path)
        .unwrap()
        .copy_snapshot(File::create(&image).unwrap())
        .unwrap();
    let mut db = ProjectStorage::open_working(&image).unwrap();
    let schema = db.schema_transaction().unwrap();
    schema
        .connection()
        .execute("UPDATE studio SET format_version=9")
        .unwrap();
    schema.commit().unwrap();
    let mut snapshot = tempfile::tempfile().unwrap();
    db.snapshot_to(&mut snapshot).unwrap();
    snapshot.rewind().unwrap();
    let mut writer = ProjectWriter::open(&path).unwrap();
    writer.publish(writer.generation(), snapshot).unwrap();
    drop(writer);
    let original = fs::read(&path).unwrap();
    assert!(matches!(
        StudioDocument::open(&path, &work, OpenMode::Saved),
        Err(DocumentError::UnsupportedVersion(9))
    ));
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn invalid_project_does_not_create_recovery_state_or_modify_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("broken.hrs");
    let bytes = [0_u8; 10240];
    fs::write(&file, bytes).unwrap();
    let root = dir.path().join("work");
    assert!(StudioDocument::open(&file, &root, OpenMode::Saved).is_err());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert!(!root.exists());
}
