use heron_dsp_runtime::protocol::{
    BinaryPayload, PluginFormat, PluginLocator, PluginStateChunk, PluginStateEnvelope,
};
use heron_project_document::{
    OpenMode, StudioDocument,
    studio_plugins::{PluginEdit, PluginSlot},
};

#[test]
fn opaque_envelopes_and_slot_history_survive_portable_studio_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Synth.hrs");
    let recover = dir.path().join("working");
    let copy = dir.path().join("Synth copy.hrs");
    let mut doc = StudioDocument::create(&path, &recover).unwrap();
    let slot = PluginSlot {
        id: "insert".into(),
        name: "Processor".into(),
        channel: "audio-1".into(),
        slot: 0,
        instrument: false,
        locator: PluginLocator {
            format: PluginFormat::Vst3,
            artifact_path: "demo.vst3".into(),
            native_id: "demo".into(),
        },
        builtin: None,
        ara_factory_class_id: Some("00000000000000000000000000000004".into()),
        audio: Default::default(),
    };
    doc.edit_plugin(&PluginEdit::Add(slot.clone()), 0, "insert")
        .unwrap();
    let data = (0..2 * 1024 * 1024 + 79).map(|n| (n % 251) as u8).collect();
    let state = PluginStateEnvelope {
        version: 1,
        chunks: vec![
            PluginStateChunk {
                key: "empty".into(),
                bytes: BinaryPayload::inline(vec![]),
            },
            PluginStateChunk {
                key: "processor".into(),
                bytes: BinaryPayload::inline(data),
            },
        ],
    };
    let edit = PluginEdit::State {
        id: slot.id.clone(),
        envelope: state.clone(),
    };
    assert_eq!(doc.edit_plugin(&edit, 1, "state").unwrap(), 2);
    assert_eq!(doc.edit_plugin(&edit, 1, "state").unwrap(), 2);
    doc.edit_plugin(&PluginEdit::Remove(slot.id.clone()), 2, "remove")
        .unwrap();
    assert!(
        doc.plugins()
            .unwrap()
            .iter()
            .all(|p| p.slot.channel == "metronome")
    );
    doc.undo(3, "restore").unwrap();
    doc.save_copy(&copy).unwrap();
    let mut reopened = StudioDocument::open(&copy, &recover, OpenMode::Ask).unwrap();
    assert_eq!(reopened.plugins().unwrap()[0].slot, slot);
    assert_eq!(reopened.plugin_state("insert", 4).unwrap(), state);
    assert!(reopened.plugin_state("insert", 3).is_err());
    reopened.undo(4, "before-state").unwrap();
    assert!(
        reopened
            .plugin_state("insert", 5)
            .unwrap()
            .chunks
            .is_empty()
    );
    reopened
        .edit_plugin(
            &PluginEdit::Enable {
                id: "insert".into(),
                enabled: false,
            },
            5,
            "bypass",
        )
        .unwrap();
    assert!(reopened.redo(6, "old-state").is_err());
    assert!(!reopened.plugins().unwrap()[0].enabled);
}
