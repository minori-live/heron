use super::*;
use heron_dsp_runtime::protocol::{
    CompiledGraphEdgeKind, ControlCommand, ControlResult, LivePluginAuxInputBus, PluginAudioMode,
};
use heron_project_document::plugin_audio::PluginAudio;
use std::{collections::BTreeMap, time::Duration};

#[tokio::test(flavor = "current_thread")]
#[ignore = "uses the pinned EQ and Gain VST3 bundles in target/bundles"]
async fn saved_live_routing_reloads_dual_mono_and_sidechain_into_engine() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("concert.hrl");
    let work = dir.path().join("working");
    let mut doc = LiveDocument::create(&saved, &work).unwrap();
    let plugins = crate::builtin::inventory().unwrap();
    let mut changes = vec![LiveEdit::Rig(RigEdit::AddChannel(LiveChannel {
        id: "side".into(),
        name: "Key".into(),
        kind: ChannelKind::Audio,
        output: Some("output-1-2".into()),
    }))];
    for (name, channel, config) in [
        (
            "eq",
            "audio-1",
            PluginAudio {
                buses: vec![LivePluginAuxInputBus {
                    input_port_key: "vst3:audio:input:1".into(),
                    channels: 2,
                    name: "Sidechain".into(),
                    source_channel_id: Some("side".into()),
                }],
                ..Default::default()
            },
        ),
        (
            "gain",
            "side",
            PluginAudio {
                mode: PluginAudioMode::DualMono,
                ..Default::default()
            },
        ),
    ] {
        let entry = plugins
            .iter()
            .find(|p| p.builtin_id == format!("live.minori.heron.{name}"))
            .unwrap();
        let mut locator = entry.portable_locator();
        locator.artifact_path = format!("builtin:{}", entry.builtin_id);
        changes.push(LiveEdit::AddPlugin {
            id: name.into(),
            channel: channel.into(),
            slot: 0,
            locator,
        });
        changes.push(LiveEdit::ConfigurePlugin {
            id: name.into(),
            audio: config,
        });
    }
    doc.edit(0, "rack", &changes).unwrap();
    doc.save().unwrap();
    doc.discard().unwrap();
    let doc = LiveDocument::open(&saved, &work, OpenMode::Ask).unwrap();
    let rig = doc.activation("project").unwrap();
    assert_eq!(
        rig.plugins
            .iter()
            .find(|p| p.id == "gain")
            .unwrap()
            .audio
            .mode,
        PluginAudioMode::DualMono
    );
    let audio = crate::audio::AudioSession::start().unwrap();
    let show = async {
        audio
            .request(ControlCommand::StartAudioEngine {
                config: heron_dsp_runtime::protocol::AudioEngineConfig {
                    backend: "mock".into(),
                    input_device_id: "custom:mock-duplex".into(),
                    output_device_id: "custom:mock-duplex".into(),
                    buffer_size: 128,
                    session_sample_rate: Some(48_000),
                },
            })
            .await
            .unwrap();
        let mut ids = BTreeMap::new();
        runtime::deploy(
            &audio,
            &rig,
            48_000,
            "show".into(),
            "patch-rack".into(),
            &mut ids,
        )
        .await
        .unwrap();
        let ControlResult::CompiledGraphSnapshot {
            snapshot: Some(graph),
        } = audio
            .request(ControlCommand::CompiledGraphSnapshot)
            .await
            .unwrap()
        else {
            panic!("empty compiled live graph")
        };
        assert!(
            graph
                .edges
                .iter()
                .any(|edge| edge.kind == CompiledGraphEdgeKind::SidechainRoute
                    && edge.target_input_port_key.as_deref() == Some("vst3:audio:input:1"))
        );
        runtime::silence(&audio, &rig, "show".into(), "silent".into())
            .await
            .unwrap();
        runtime::release(&audio, &mut ids).await.unwrap();
        runtime::stop(&audio).await.unwrap();
    };
    tokio::pin!(show);
    tokio::time::timeout(Duration::from_secs(35),async{
        loop{tokio::select!{()=&mut show=>break,()=tokio::time::sleep(Duration::from_millis(2))=>{audio.host.drain_ui_work().unwrap();}}}
    }).await.unwrap();
    audio.host.close_and_wait().unwrap();
}
