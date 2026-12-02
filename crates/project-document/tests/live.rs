use heron_dsp_runtime::protocol::{
    BinaryPayload, PluginFormat, PluginLocator, PluginStateChunk, PluginStateEnvelope,
};
use heron_project_document::{
    OpenMode,
    live::{CaptureSelection, Field, FieldValue, LiveDocument, LiveEdit},
};
use std::error::Error;
use std::fs;

fn state() -> Field {
    Field::PluginState {
        id: "instrument".into(),
    }
}
fn bytes(value: &[u8]) -> FieldValue {
    let chunks = if value.is_empty() {
        vec![]
    } else {
        vec![PluginStateChunk {
            key: "component".into(),
            bytes: BinaryPayload::inline(value.to_vec()),
        }]
    };
    FieldValue::State(PluginStateEnvelope { version: 1, chunks })
}
fn set(layer: &str, value: Option<FieldValue>) -> LiveEdit {
    LiveEdit::SetField {
        layer: layer.into(),
        field: state(),
        value,
    }
}
fn hierarchy() -> Vec<LiveEdit> {
    vec![
        LiveEdit::AddSet {
            id: "set".into(),
            name: "Set".into(),
        },
        LiveEdit::AddPatch {
            id: "patch".into(),
            set: "set".into(),
            name: "Patch".into(),
        },
        LiveEdit::AddPlugin {
            id: "instrument".into(),
            channel: "audio-1".into(),
            slot: 0,
            locator: PluginLocator {
                format: PluginFormat::Vst3,
                artifact_path: "test.vst3".into(),
                native_id: "test".into(),
            },
        },
        set("project", Some(bytes(b"root"))),
    ]
}

#[test]
fn standalone_snapshot_roundtrips_empty_overrides_and_recovers_unsaved_edits()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("show.hrl");
    let work = dir.path().join("recover");
    let mut live = LiveDocument::create(&file, &work)?;
    assert_eq!(live.edit(0, "build", &hierarchy())?, 1);
    live.edit(1, "empty", &[set("set", Some(bytes(b"")))])?;
    assert_eq!(live.resolve("patch", &state())?.unwrap().value, bytes(b""));
    live.save()?;
    assert!(LiveDocument::open(&file, &work, OpenMode::Saved).is_err());
    let copy = dir.path().join("copy.hrl");
    fs::copy(&file, &copy)?;
    drop(live);
    let clean = LiveDocument::open(&copy, &dir.path().join("clean"), OpenMode::Ask)?;
    let resolved = clean.resolve("patch", &state())?.unwrap();
    assert_eq!(resolved.owner, "set");
    assert_eq!(resolved.value, bytes(b""));
    let mut live = LiveDocument::open(&file, &work, OpenMode::Ask)?;
    live.edit(2, "revert", &[set("set", None)])?;
    drop(live);
    assert!(LiveDocument::open(&file, &work, OpenMode::Ask).is_err());
    let mut live = LiveDocument::open(&file, &work, OpenMode::Recover)?;
    assert_eq!(live.resolve("patch", &state())?.unwrap().owner, "project");
    live.undo(3, "undo revert")?;
    assert_eq!(live.resolve("patch", &state())?.unwrap().value, bytes(b""));
    live.redo(4, "redo revert")?;
    assert_eq!(
        live.resolve("patch", &state())?.unwrap().value,
        bytes(b"root")
    );
    live.discard()?;
    Ok(())
}

#[test]
fn capture_selected_patch_state_preserves_changes_made_after_preview() -> Result<(), Box<dyn Error>>
{
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("show.hrl");
    let recovery = dir.path().join("work");
    let mut doc = LiveDocument::create(&file, &recovery)?;
    doc.edit(0, "init", &hierarchy())?;
    let mut show = doc.acknowledge_activation("patch", 3, 1)?;
    assert!(show.observe(&doc, 2, state(), bytes(b"stale")).is_err());
    show.observe(&doc, 3, state(), bytes(b"one"))?;
    let preview = show.preview(&doc)?;
    show.observe(&doc, 3, state(), bytes(b"root"))?;
    assert!(!show.has_changes());
    doc.save()?;
    assert_eq!(
        doc.resolve("patch", &state())?.unwrap().value,
        bytes(b"root")
    );
    let selection = [CaptureSelection {
        field: state(),
        destination: "patch".into(),
    }];
    assert_eq!(show.capture(&mut doc, &preview, &selection, "capture")?, 2);
    assert_eq!(show.capture(&mut doc, &preview, &selection, "capture")?, 2);
    assert_eq!(
        doc.resolve("patch", &state())?.unwrap().value,
        bytes(b"one")
    );
    assert_eq!(doc.resolve("set", &state())?.unwrap().value, bytes(b"root"));
    assert!(show.has_changes());
    assert!(show.acknowledge_stop(&mut doc, 3, false).is_err());
    show.acknowledge_stop(&mut doc, 3, true)?;
    doc.undo(2, "undo capture")?;
    assert_eq!(doc.resolve("patch", &state())?.unwrap().owner, "project");
    assert_eq!(doc.edit(0, "init", &hierarchy())?, 1);
    Ok(())
}

#[test]
fn live_rig_commits_routing_bindings_and_typed_overrides_as_one_edit() -> Result<(), Box<dyn Error>>
{
    use heron_project_document::live::{
        ChannelField, ChannelKind, LiveChannel, LiveSend, MidiBinding, MidiInput, MidiMessage,
        RigConfiguration, RigEdit, SendTap,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("scene.hrl");
    let root = dir.path().join("recovery");
    let mut doc = LiveDocument::create(&path, &root)?;
    let aux = LiveChannel {
        id: "aux".into(),
        name: "FX".into(),
        kind: ChannelKind::Aux,
        output: Some("output-1-2".into()),
    };
    let send = LiveSend {
        id: "send".into(),
        source: "audio-1".into(),
        destination: "aux".into(),
        tap: SendTap::Post,
    };
    let binding = MidiBinding {
        id: "key".into(),
        port_id: "midi-a".into(),
        port_name: "Keyboard".into(),
        channel: 1,
        message: MidiMessage::ControlChange,
        number: 7,
        input: MidiInput::Absolute,
        target: Field::Channel {
            id: "aux".into(),
            field: ChannelField::GainDb,
        },
        switch: None,
        transform_profile: None,
    };
    let config = RigConfiguration {
        name: "Tour rig".into(),
        enabled_midi_devices: vec!["midi-a".into()],
        ..Default::default()
    };
    let edits = [
        LiveEdit::Rig(RigEdit::Configure(config.clone())),
        LiveEdit::Rig(RigEdit::AddChannel(aux)),
        LiveEdit::Rig(RigEdit::AddSend(send.clone())),
        LiveEdit::Rig(RigEdit::SetBinding {
            id: "key".into(),
            binding: Some(binding.clone()),
        }),
    ];
    assert_eq!(doc.edit(0, "rig", &edits)?, 1);
    let feedback = LiveSend {
        id: "loop".into(),
        source: "aux".into(),
        destination: "audio-1".into(),
        tap: SendTap::Pre,
    };
    assert!(
        doc.edit(1, "bad route", &[LiveEdit::Rig(RigEdit::AddSend(feedback))])
            .is_err()
    );
    doc.save()?;
    drop(doc);
    let mut doc = LiveDocument::open(&path, &root, OpenMode::Ask)?;
    assert_eq!(doc.configuration()?, config);
    assert_eq!(doc.bindings()?, vec![binding]);
    assert_eq!(doc.sends()?, vec![send]);
    doc.undo(1, "undo rig")?;
    assert!(doc.bindings()?.is_empty());
    assert!(doc.sends()?.is_empty());
    assert!(doc.channels()?.iter().all(|c| c.id != "aux"));
    Ok(())
}
