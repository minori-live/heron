use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};

use heron_project_container::{ContainerError, ProjectWriter, SavedProject};

#[test]
fn one_file_carries_audio_and_snapshot_and_edits_reuse_audio() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.hrs");
    let mut project = ProjectWriter::create_new(&path).unwrap();
    let audio = vec![0x56; 256 * 1024];
    let extent = project.append_media(&audio[..]).unwrap();
    project.sync_media().unwrap();
    project.publish(0, &b"first"[..]).unwrap();
    let mut old = SavedProject::open(&path).unwrap();
    assert!(matches!(
        ProjectWriter::open(&path),
        Err(ContainerError::Busy)
    ));
    let size = fs::metadata(&path).unwrap().len();
    struct FailingSource;
    impl Read for FailingSource {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("source disconnected"))
        }
    }
    assert!(
        project
            .append_media((&b"partial append"[..]).chain(FailingSource))
            .is_err()
    );
    assert_eq!(fs::metadata(&path).unwrap().len(), size);
    assert!(matches!(
        project.publish(0, &b"stale"[..]),
        Err(ContainerError::StaleGeneration)
    ));
    project.publish(1, &b"second"[..]).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len() - size, 6);

    let copy = dir.path().join("copy.hrs");
    fs::copy(path, &copy).unwrap();
    let mut reopened = SavedProject::open(&copy).unwrap();
    let mut out = Vec::new();
    reopened.copy_snapshot(&mut out).unwrap();
    assert_eq!(out, b"second");
    out.clear();
    reopened.copy_asset(extent, &mut out).unwrap();
    assert_eq!(out, audio);
    out.clear();
    old.copy_snapshot(&mut out).unwrap();
    assert_eq!(out, b"first");
}

#[test]
fn torn_root_or_snapshot_and_unpublished_tail_retain_previous_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recovery.hrs");
    let mut project = ProjectWriter::create_new(&path).unwrap();
    project.publish(0, &b"one"[..]).unwrap();
    project.append_media(&b"abandoned import"[..]).unwrap();
    drop(project);
    assert_eq!(SavedProject::open(&path).unwrap().generation(), 1);
    let mut project = ProjectWriter::open(&path).unwrap();
    project.publish(1, &b"two"[..]).unwrap();
    drop(project);
    for offset in [4096 + 20, fs::metadata(&path).unwrap().len() - 1] {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        let mut original = [0];
        file.read_exact(&mut original).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&[original[0] ^ 0xff]).unwrap();
        file.sync_all().unwrap();
        assert_eq!(SavedProject::open(&path).unwrap().generation(), 1);
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&original).unwrap();
        file.sync_all().unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "set HERON_TEST_CAPACITY_DIR to a fresh tmpfs mounted with size=1M"]
fn disk_full_preserves_saved_audio_and_allows_retry() {
    let scratch = std::env::var_os("HERON_TEST_CAPACITY_DIR").unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let path = dir.path().join("full.hrs");
    let mut project = ProjectWriter::create_new(&path).unwrap();
    let audio = project.append_media(&b"saved audio"[..]).unwrap();
    project.publish(0, &b"first"[..]).unwrap();
    let size = fs::metadata(&path).unwrap().len();
    for publish in [false, true] {
        let bytes = std::io::repeat(0x12).take(2 * 1024 * 1024);
        let error = if publish {
            project.publish(1, bytes).unwrap_err()
        } else {
            project.append_media(bytes).unwrap_err()
        };
        assert!(
            matches!(error, ContainerError::Io(ref e) if e.kind() == std::io::ErrorKind::StorageFull)
        );
        assert_eq!(fs::metadata(&path).unwrap().len(), size);
        let mut saved = SavedProject::open(&path).unwrap();
        assert_eq!(saved.generation(), 1);
        let mut bytes = Vec::new();
        saved.copy_asset(audio, &mut bytes).unwrap();
        assert_eq!(bytes, b"saved audio");
    }
    project.publish(1, &b"second"[..]).unwrap();
    assert_eq!(SavedProject::open(&path).unwrap().generation(), 2);
}
