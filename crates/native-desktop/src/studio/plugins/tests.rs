use super::*;
use crate::document::Edit;
use heron_dsp_runtime::protocol::*;
use heron_project_document::{OpenMode, midi::MidiNoteChange, studio_plugins::PluginSlot};
use std::time::Duration;

mod ara;
mod missing;
mod routing;

#[tokio::test(flavor = "current_thread")]
#[ignore = "requires the pinned Heron VST3 bundle installed in target/bundles"]
async fn portable_rack_restores_native_state_and_bounces_midi_with_isolated_processors() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let audio = AudioSession::start().unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let recovery = fixture.path().join("working");
    let (doc, mut state) = Document::open(fixture.path().join("mix.hrs"), recovery.clone(), None)
        .await
        .unwrap();
    state = doc
        .edit(
            Edit::AddChannel {
                id: "keys".into(),
                name: "Keys".into(),
                kind: "instrument".into(),
            },
            &state,
            "channel".into(),
        )
        .await
        .unwrap();
    state = doc
        .edit(
            Edit::NewMidiClip {
                channel: "keys".into(),
                start: 0,
                length: 960,
            },
            &state,
            "midi".into(),
        )
        .await
        .unwrap();
    let clip = state.musical.midi_clips[0].id.clone();
    state = doc
        .edit(
            Edit::MidiNote {
                clip,
                change: MidiNoteChange::Insert(LiveMidiNote {
                    start_tick: 0,
                    duration_ticks: 480,
                    channel: 0,
                    key: 69,
                    velocity: 100,
                    release_velocity: 0,
                }),
            },
            &state,
            "note".into(),
        )
        .await
        .unwrap();
    let entries = builtin::inventory().unwrap();
    for id in ["sine", "gain"] {
        let builtin_id = format!("live.minori.heron.{id}");
        let entry = entries.iter().find(|e| e.builtin_id == builtin_id).unwrap();
        let slot = PluginSlot {
            id: id.into(),
            name: entry.name.clone(),
            channel: "keys".into(),
            slot: 0,
            instrument: entry.instrument(),
            locator: entry.portable_locator(),
            builtin: Some(builtin_id),
            ara_factory_class_id: None,
            audio: Default::default(),
        };
        state = doc
            .edit(Edit::Plugin(PluginEdit::Add(slot)), &state, id.into())
            .await
            .unwrap();
    }
    let rack = Rack::default();
    let sequence = async {
        let start = |rate| ControlCommand::StartAudioEngine {
            config: AudioEngineConfig {
                backend: "mock".into(),
                input_device_id: "custom:mock-duplex".into(),
                output_device_id: "custom:mock-duplex".into(),
                buffer_size: 128,
                session_sample_rate: Some(rate),
            },
        };
        audio.request(start(44_100)).await.unwrap();
        rack.deploy(&audio, &doc, &state, "play".into())
            .await
            .unwrap();
        let gain = rack
            .open_slot(&audio, &doc, &state, "gain", "editor".into())
            .await
            .unwrap();
        assert_eq!(gain, rack.active.borrow()["gain"].handle);
        assert!(!rack.retires(&gain, &state, 44_100));
        assert!(!rack.retires("analysis-instance", &state, 48_000));
        let ControlResult::PluginParameters { parameters } = audio
            .request(ControlCommand::PluginParameters {
                instance_id: gain.clone(),
            })
            .await
            .unwrap()
        else {
            panic!("missing plug-in parameters")
        };
        let param = parameters
            .into_iter()
            .find(|p| p.title.eq_ignore_ascii_case("gain"))
            .unwrap();
        audio
            .request(ControlCommand::SetPluginParameter {
                instance_id: gain.clone(),
                parameter_key: param.parameter_key.clone(),
                value: -12.0,
                gesture: ParameterGesture::Perform,
            })
            .await
            .unwrap();
        // A new device rate replaces the editor's processor before the first
        // save. Its pending -12 dB edit still has to reach the saved document.
        assert!(rack.retires(&gain, &state, 48_000));
        audio.request(start(48_000)).await.unwrap();
        rack.deploy(&audio, &doc, &state, "change-rate".into())
            .await
            .unwrap();
        assert!(plugin_instance::state(&audio, &gain).await.is_err());
        let gain = rack.active.borrow()["gain"].handle.clone();
        rack.capture(&audio, &doc, &mut state, "capture".into())
            .await
            .unwrap();
        assert!(
            state
                .plugins
                .iter()
                .find(|p| p.slot.id == "gain")
                .unwrap()
                .state_id
                > 0
        );
        let missing = missing::add_unavailable_gain(&doc, &mut state, fixture.path()).await;
        routing::studio_slots(&doc, &mut state).await;
        let copy = fixture.path().join("portable.hrs");
        doc.edit(Edit::SaveCopy(copy.clone()), &state, "save-copy".into())
            .await
            .unwrap();
        rack.release(&audio, &state, "release".into())
            .await
            .unwrap();
        assert!(plugin_instance::state(&audio, &gain).await.is_err());
        doc.close(true).await.unwrap();
        let saved = std::fs::read(&copy).unwrap();
        let (reopened, mut state) = Document::open(copy.clone(), recovery, Some(OpenMode::Ask))
            .await
            .unwrap();
        assert!(missing_sources(&state.plugins).contains_key("missing-gain"));
        let unavailable = rack
            .deploy(&audio, &reopened, &state, "reopen".into())
            .await
            .unwrap();
        assert_eq!(unavailable.keys().collect::<Vec<_>>(), ["missing-gain"]);
        routing::assert_graph(&audio).await;
        missing
            .verify_bypass_and_restore(&rack, &audio, &reopened, &mut state)
            .await;
        assert_eq!(std::fs::read(&copy).unwrap(), saved);
        let gain = rack.active.borrow()["gain"].handle.clone();
        let ControlResult::PluginParameters { parameters } = audio
            .request(ControlCommand::PluginParameters {
                instance_id: gain.clone(),
            })
            .await
            .unwrap()
        else {
            panic!("missing restored parameters")
        };
        let restored = parameters
            .iter()
            .find(|p| p.parameter_key == param.parameter_key)
            .unwrap();
        assert!((restored.value + 12.0).abs() < 0.001, "{restored:?}");
        let mut graph = arrangement::graph(&state, 48_000).unwrap();
        let mut offline = rack
            .prepare(&audio, &reopened, &state, 48_000, "offline".into())
            .await
            .unwrap();
        assert_ne!(offline.slots["gain"].handle, gain);
        graph.plugins = std::mem::take(&mut offline.plugins);
        let output = fixture.path().join("mix.wav");
        let request = BounceOutputRenderRequest {
            operation_id: "bounce".into(),
            graph_revision: state.revision as u64,
            graph,
            output_channel_id: "output-1-2".into(),
            start_frame: 0,
            end_frame: 24_000,
            target_sample_rate: 48_000,
            channel_mode: BounceChannelMode::Stereo,
            include_tail: false,
            encoding: BounceEncoding::WavFloat,
            normalization: BounceNormalization::Off,
            scratch_path: fixture.path().join("scratch").to_str().unwrap().into(),
            encoded_path: output.to_str().unwrap().into(),
        };
        let mut command = ControlCommand::StartBounceOutput {
            request: Box::new(request),
        };
        loop {
            let ControlResult::BounceOutput { status } = audio.request(command).await.unwrap()
            else {
                panic!("missing bounce")
            };
            match status.state {
                BounceJobState::Running => tokio::time::sleep(Duration::from_millis(5)).await,
                BounceJobState::Completed => {
                    assert!(status.sample_peak.unwrap() > 0.01);
                    break;
                }
                _ => panic!("bounce failed: {status:?}"),
            }
            command = ControlCommand::BounceOutputStatus {
                operation_id: "bounce".into(),
            };
        }
        assert!(std::fs::metadata(output).unwrap().len() > 24_000 * 2 * 4);
        rack.retire(&audio, &mut offline).await.unwrap();
        assert!(plugin_instance::state(&audio, &gain).await.is_ok());
        rack.release(&audio, &state, "close".into()).await.unwrap();
        audio
            .request(ControlCommand::StopAudioEngine)
            .await
            .unwrap();
        reopened.close(false).await.unwrap();
    };
    tokio::pin!(sequence);
    tokio::time::timeout(Duration::from_secs(45),async{
        loop{tokio::select!{()=&mut sequence=>break,()=tokio::time::sleep(Duration::from_millis(2))=>{audio.host.drain_ui_work().unwrap();}}}
    }).await.expect("native rack control sequence timed out");
    audio.host.close_and_wait().unwrap();
}
