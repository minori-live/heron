use heron_project_container::{ProjectWriter, SavedProject};
use heron_project_document::{DocumentError, OpenMode, StudioDocument};
use heron_project_storage::ProjectStorage;
use std::fs::{self, File};
use std::io::{Seek, Write};

#[test]
fn older_midi_input_settings_preserve_the_route_and_default_to_monitoring() {
    let old = rmp_serde::to_vec(&(false, Some("port-1"), Some("Keys"), Some(3_u8))).unwrap();
    let input: heron_project_document::MidiTrackInput = rmp_serde::from_slice(&old).unwrap();
    assert!(input.monitoring && !input.armed);
    assert_eq!(input.port_id.as_deref(), Some("port-1"));
    assert_eq!(input.port_name.as_deref(), Some("Keys"));
    assert_eq!(input.channel, Some(3));
}

#[test]
fn version_one_live_adds_sidechain_storage_in_the_private_copy() {
    check_live_upgrade(1);
}

#[test]
fn version_three_live_adds_channel_colors_in_the_private_copy() {
    check_live_upgrade(3);
}

fn check_live_upgrade(version: u8) {
    use heron_project_document::live::{LiveDocument, LiveEdit, RigEdit};
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("show.hrl");
    let work = dir.path().join("working");
    LiveDocument::create(&saved, &work)
        .unwrap()
        .discard()
        .unwrap();
    let legacy = dir.path().join("legacy.db");
    fs::copy(&saved, &legacy).unwrap();
    let mut db = ProjectStorage::open_working(&legacy).unwrap();
    let schema = db.schema_transaction().unwrap();
    let c = schema.connection();
    if version == 1 {
        c.execute("DROP TABLE plugin_audio; DROP TABLE live_output; DROP TABLE live_monitor")
            .unwrap();
    }
    c.execute(format!(
        "DROP TABLE live_channel_color; UPDATE live_document SET format_version={version}"
    ))
    .unwrap();
    schema.commit().unwrap();
    db.snapshot_to(File::create(&saved).unwrap()).unwrap();
    let before = fs::read(&saved).unwrap();
    let doc = LiveDocument::open(&saved, &work, OpenMode::Saved).unwrap();
    let rig = doc.activation("project").unwrap();
    assert!(rig.plugins.is_empty());
    assert!(rig.colors.is_empty());
    assert_eq!(rig.outputs["output-1-2"], [1, 2]);
    doc.discard().unwrap();
    assert_eq!(fs::read(&saved).unwrap(), before);
    let mut doc = LiveDocument::open(&saved, &work, OpenMode::Saved).unwrap();
    doc.edit(
        0,
        "color",
        &[LiveEdit::Rig(RigEdit::SetChannelColor {
            channel: "audio-1".into(),
            rgb: Some(0x123456),
        })],
    )
    .unwrap();
    doc.save().unwrap();
    drop(doc);
    let reopened = LiveDocument::open(&saved, &work, OpenMode::Saved).unwrap();
    assert_eq!(
        reopened.activation("project").unwrap().colors["audio-1"],
        0x123456
    );
}

#[test]
fn version_one_studio_gains_native_tables_without_rewriting_its_saved_generation() {
    check_studio_upgrade(1);
}
#[test]
fn version_seven_studio_gains_bus_lanes_in_its_private_copy() {
    check_studio_upgrade(7);
}
#[test]
fn version_eight_studio_keeps_its_existing_arrangement_order() {
    check_studio_upgrade(8);
}
fn check_studio_upgrade(version: u8) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("v{version}.hrs"));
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
    let c = schema.connection();
    c.execute("DROP VIEW studio_arrangement_tracks; DROP TABLE studio_track_order")
        .unwrap();
    if version < 8 {
        c.execute("DROP VIEW studio_signal_edges; DROP VIEW studio_signal_routes; DROP VIEW studio_bus_inputs; DROP TABLE mixer_route_lane; DROP TABLE mixer_bus_input; DROP TABLE mixer_strip_setting").unwrap();
    } else {
        // A saved v8 project can put its first instrument after the default audio track.
        c.execute(
            "INSERT INTO mixer_channel(id,name,kind,sort_order,gain_db,output_id)
                   VALUES('legacy-keys','Keys','instrument',7,0,'output-1-2'),
                         ('legacy-audio','Vocal','audio',9,0,'output-1-2')",
        )
        .unwrap();
    }
    if version == 1 {
        c.execute("DROP TABLE plugin_audio; DROP TABLE studio_plugin_alias; DROP TABLE studio_plugin_chunk; DROP TABLE studio_plugin; DROP TABLE mixer_send; DROP TABLE audio_clip_region").unwrap();
    }
    c.execute(format!("UPDATE studio SET format_version={version}"))
        .unwrap();
    schema.commit().unwrap();
    let mut snapshot = tempfile::tempfile().unwrap();
    db.snapshot_to(&mut snapshot).unwrap();
    snapshot.rewind().unwrap();
    let mut writer = ProjectWriter::open(&path).unwrap();
    writer.publish(writer.generation(), snapshot).unwrap();
    drop(writer);
    let original = fs::read(&path).unwrap();
    let mut upgraded = StudioDocument::open(&path, &work, OpenMode::Ask).unwrap();
    assert_eq!(
        upgraded.plugins().unwrap()[0].slot.id,
        heron_project_document::studio_plugins::METRONOME_SLOT
    );
    assert!(upgraded.sends().unwrap().is_empty());
    assert!(upgraded.mixer_settings().unwrap().colors.is_empty());
    assert_eq!(upgraded.channels().unwrap()[0].gain_db, -8.);
    assert_eq!(upgraded.revision().unwrap(), 1);
    assert_eq!(fs::read(&path).unwrap(), original);
    if version == 8 {
        assert_eq!(
            upgraded.timeline_channel_ids().unwrap(),
            ["audio-1", "legacy-keys", "legacy-audio"]
        );
        upgraded
            .add_channel("new-keys", "Bass", "instrument", 1, "new-track")
            .unwrap();
        let expected = ["audio-1", "new-keys", "legacy-keys", "legacy-audio"];
        assert_eq!(upgraded.timeline_channel_ids().unwrap(), expected);
        upgraded.undo(2, "undo-new").unwrap();
        assert_eq!(
            upgraded.timeline_channel_ids().unwrap(),
            ["audio-1", "legacy-keys", "legacy-audio"]
        );
        upgraded.redo(3, "redo-new").unwrap();
        upgraded.save().unwrap();
        drop(upgraded);
        let reopened = StudioDocument::open(&path, &work, OpenMode::Saved).unwrap();
        assert_eq!(reopened.timeline_channel_ids().unwrap(), expected);
        return;
    }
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
