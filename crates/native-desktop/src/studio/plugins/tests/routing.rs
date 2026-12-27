use super::*;
use crate::plugin_routing::{route_sidechain, sidechain_inputs};
use heron_project_document::plugin_audio::PluginAudio;

#[test]
fn editor_routes_only_the_selected_aux_input_using_the_plugins_port_identity() {
    let class: crate::editor::Class = serde_json::from_value(serde_json::json!({
        "classId":"test", "name":"Dynamics", "categories":["Fx"],
        "buses":[
            {"index":0,"direction":"input","kind":"main","channels":2,"name":"Stereo"},
            {"index":1,"direction":"input","kind":"aux","channels":2,"name":"Key"},
            {"index":2,"direction":"input","kind":"aux","channels":1,"name":"Duck","portKey":"duck"}
        ]
    }))
    .unwrap();
    let ports = sidechain_inputs(class.clone(), PluginFormat::Vst3);
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[0].input_port_key, "vst3:audio:input:1");
    assert_eq!(
        sidechain_inputs(class, PluginFormat::Clap),
        [ports[1].clone()]
    );
    let original = sidechain("keys");
    let patched = route_sidechain(&original, &ports[1], Some("drums".into()));
    assert_eq!(patched.buses[1].source_channel_id.as_deref(), Some("drums"));
    assert_eq!(patched.buses[1].input_port_key, "duck");
    assert_eq!(route_sidechain(&patched, &ports[1], None), original);
}

pub(crate) fn sidechain(source: &str) -> PluginAudio {
    PluginAudio {
        buses: vec![LivePluginAuxInputBus {
            input_port_key: "vst3:audio:input:1".into(),
            channels: 2,
            name: "Sidechain".into(),
            source_channel_id: Some(source.into()),
        }],
        ..Default::default()
    }
}

pub(super) async fn studio_slots(doc: &Document, state: &mut Snapshot) {
    let gain = PluginEdit::Audio {
        id: "gain".into(),
        audio: PluginAudio {
            mode: PluginAudioMode::DualMono,
            ..Default::default()
        },
    };
    *state = doc
        .edit(Edit::Plugin(gain), state, "dual-mono".into())
        .await
        .unwrap();
    let eq = builtin::inventory()
        .unwrap()
        .into_iter()
        .find(|e| e.builtin_id.ends_with(".eq"))
        .unwrap();
    let mut slot = PluginSlot {
        id: "eq".into(),
        channel: "audio-1".into(),
        name: eq.name.clone(),
        slot: 1,
        instrument: false,
        locator: eq.portable_locator(),
        builtin: Some(eq.builtin_id),
        ara_factory_class_id: None,
        audio: sidechain("keys"),
    };
    *state = doc
        .edit(
            Edit::Plugin(PluginEdit::Add(slot.clone())),
            state,
            "key-eq".into(),
        )
        .await
        .unwrap();
    slot.audio = sidechain("audio-1");
    assert!(
        doc.edit(
            Edit::Plugin(PluginEdit::Audio {
                id: "eq".into(),
                audio: slot.audio
            }),
            state,
            "invalid-feedback".into()
        )
        .await
        .is_err()
    );
}

pub(super) async fn assert_graph(audio: &AudioSession) {
    let ControlResult::CompiledGraphSnapshot {
        snapshot: Some(graph),
    } = audio
        .request(ControlCommand::CompiledGraphSnapshot)
        .await
        .unwrap()
    else {
        panic!("no deployed graph")
    };
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| edge.kind == CompiledGraphEdgeKind::SidechainRoute
                && edge.target_input_port_key.as_deref() == Some("vst3:audio:input:1")),
        "missing external input edge: {:?}",
        graph.edges
    );
}
