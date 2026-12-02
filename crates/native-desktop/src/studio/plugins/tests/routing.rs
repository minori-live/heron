use super::*;
use heron_project_document::plugin_audio::PluginAudio;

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
