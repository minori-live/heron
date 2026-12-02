use heron_project_document::{DocumentError, OpenMode, StudioDocument};
use std::{path::Path, process::Command};

#[test]
fn process_exit_resolves_a_committed_edit_against_the_last_published_save() {
    const PHASE: &str = "HERON_DOCUMENT_CRASH_FIXTURE";
    if let Ok(phase) = std::env::var(PHASE) {
        let mut doc =
            StudioDocument::open(Path::new("show.hrs"), Path::new("work"), OpenMode::Ask).unwrap();
        doc.set_gain("audio-1", -18., 0, "fader").unwrap();
        if phase == "saved" {
            doc.save().unwrap();
        }
        // Simulate losing the host after the acknowledgement. No Rust
        // destructors, document close, or database drop run in this process.
        std::process::exit(0);
    }
    for phase in ["edited", "saved"] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("show.hrs");
        let work = root.path().join("work");
        drop(StudioDocument::create(&path, &work).unwrap());
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "process_exit_resolves_a_committed_edit_against_the_last_published_save",
            ])
            .env(PHASE, phase)
            .current_dir(root.path())
            .status()
            .unwrap();
        assert!(child.success());
        let mode = if phase == "saved" {
            OpenMode::Ask
        } else {
            assert!(matches!(
                StudioDocument::open(&path, &work, OpenMode::Ask),
                Err(DocumentError::RecoveryAvailable)
            ));
            OpenMode::Recover
        };
        let doc = StudioDocument::open(&path, &work, mode).unwrap();
        assert_eq!(doc.channels().unwrap()[0].gain_db, -18.);
        assert_eq!(doc.operation_revision("fader").unwrap(), Some(1));
        assert_eq!(doc.is_dirty(), phase == "edited");
    }
}
