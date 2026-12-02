use super::*;
use crate::{builtin, editor::Editor};
use heron_dsp_runtime::protocol::{AudioEngineConfig, MidiControlEventKind};
use heron_project_document::{
    OpenMode,
    studio_plugins::{PluginEdit, PluginSlot},
};

fn cc(value: u8) -> MidiControlEvent {
    MidiControlEvent {
        generation: 1,
        timestamp_microseconds: 1,
        port_id: "surface".into(),
        port_name: "Surface".into(),
        channel: 1,
        kind: MidiControlEventKind::ControlChange { number: 7, value },
    }
}

#[test]
fn application_bindings_follow_ordered_strips_and_preserve_custom_profiles() {
    crate::tasks::run_ui_test(|| run_routes(false));
}
#[test]
#[ignore = "requires the pinned bundled Heron Gain VST3"]
fn application_binding_resolves_persisted_alias_to_the_active_native_parameter() {
    crate::tasks::run_ui_test(|| run_routes(true));
}
async fn run_routes(real_plugin: bool) {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("controls.hrs");
    let recovery = root.path().join("journal");
    let (doc, mut state) = Document::open(path.clone(), recovery.clone(), None)
        .await
        .unwrap();
    for (id, kind) in [("aux", "aux"), ("keys", "instrument")] {
        state = doc
            .edit(
                Edit::AddChannel {
                    id: id.into(),
                    name: id.into(),
                    kind: kind.into(),
                },
                &state,
                format!("add-{id}"),
            )
            .await
            .unwrap();
    }
    let audio = AudioSession::start().unwrap();
    let status = signal(String::new());
    let s = Session::new(audio.clone(), Editor::new(audio.clone(), status), status);
    let commands = Rc::new(RefCell::new(Vec::new()));
    let collect = commands.clone();
    let c = Controller {
        studio: s.clone(),
        prefs: signal(Rc::new(Preferences::default())),
        learn: signal(None),
        ports: signal(vec![]),
        motion: RefCell::default(),
        parameters: signal(None),
        command: Rc::new(move |id| collect.borrow_mut().push(id.to_owned())),
    };
    let run = async {
        let mut prefs:Preferences=serde_json::from_value(serde_json::json!({
            "transformProfiles":[{"id":"custom","name":"Reverse","type":"absolute","segments":[{"kind":"linear","inputStart":0,"inputEnd":1,"outputStart":1,"outputEnd":0}]}],
            "bindings":[
              {"id":"gain","address":{"type":"control-change","channel":1,"number":7,"portId":"surface","portName":"Old name"},"input":{"type":"absolute"},"target":{"type":"mixer","channelIndex":1,"parameter":"gain"},"transformProfileId":"custom"},
              {"id":"command","address":{"type":"control-change","channel":1,"number":7,"portId":"surface","portName":"Surface"},"input":{"type":"absolute"},"target":{"type":"application-command","command":"project.settings"}}
            ]})).unwrap();
        prefs.validate().unwrap();
        assert_eq!(ordered(&state)[1].id, "keys");
        if real_plugin {
            let gain = builtin::inventory()
                .unwrap()
                .into_iter()
                .find(|e| e.builtin_id == "live.minori.heron.gain")
                .unwrap();
            for id in ["insert", "other"] {
                let slot = PluginSlot {
                    id: id.into(),
                    channel: if id == "insert" { "keys" } else { "aux" }.into(),
                    name: gain.name.clone(),
                    slot: 0,
                    instrument: false,
                    locator: gain.portable_locator(),
                    builtin: Some(gain.builtin_id.clone()),
                    ara_factory_class_id: None,
                    audio: Default::default(),
                };
                state = doc
                    .edit(
                        Edit::Plugin(PluginEdit::Add(slot)),
                        &state,
                        format!("add-{id}"),
                    )
                    .await
                    .unwrap();
            }
            let alias = |id: &str| {
                Edit::Plugin(PluginEdit::Alias {
                    id: id.into(),
                    alias: "vocal.main".into(),
                })
            };
            state = doc
                .edit(alias("insert"), &state, "alias".into())
                .await
                .unwrap();
            assert!(
                doc.edit(alias("other"), &state, "duplicate".into())
                    .await
                    .is_err()
            );
            state = doc
                .edit(Edit::Undo, &state, "undo-alias".into())
                .await
                .unwrap();
            assert!(state.plugins.iter().all(|p| p.control_alias.is_none()));
            state = doc
                .edit(Edit::Redo, &state, "redo-alias".into())
                .await
                .unwrap();
            audio
                .request(ControlCommand::StartAudioEngine {
                    config: AudioEngineConfig {
                        backend: "mock".into(),
                        input_device_id: "custom:mock-duplex".into(),
                        output_device_id: "custom:mock-duplex".into(),
                        buffer_size: 128,
                        session_sample_rate: Some(48_000),
                    },
                })
                .await
                .unwrap();
            s.deploy(&doc, &state).await.unwrap();
            let id = s.rack.active_handle("insert").unwrap();
            let meta = crate::plugin_instance::controllable_parameters(&audio, &id)
                .await
                .unwrap()
                .into_iter()
                .find(|p| p.title.eq_ignore_ascii_case("gain"))
                .unwrap();
            let mut binding = prefs.bindings[0].clone();
            binding.id = "plug".into();
            binding.target = Target::PluginParameter {
                control_alias: "vocal.main".into(),
                parameter_key: meta.parameter_key,
            };
            binding.transform_profile_id = Some(transforms::LINEAR.into());
            prefs.bindings.push(binding);
        }
        c.save(prefs.clone()).unwrap();
        let original = &prefs.bindings[0];
        let learn = Learn {
            target: original.target.clone(),
            input: original.input,
            profile: original.transform_profile_id.clone(),
            port: Some("surface".into()),
            replace: Some(original.id.clone()),
        };
        let mut other = cc(64);
        other.port_id = "unselected".into();
        c.learn_event(&learn, &[other]).unwrap();
        assert_eq!(
            c.prefs.get_untracked().bindings[0].address.port_name,
            "Old name"
        );
        c.learn_event(&learn, &[cc(64)]).unwrap();
        let mut restored: Preferences =
            serde_json::from_str(&Storage::get_item(STORAGE_KEY).unwrap()).unwrap();
        assert_eq!(restored.bindings.len(), prefs.bindings.len());
        assert_eq!(
            restored
                .bindings
                .iter()
                .find(|b| b.id == "gain")
                .unwrap()
                .address
                .port_name,
            "Surface"
        );
        restored.validate().unwrap();
        s.state.set(Some(state));
        s.document.replace(Some(doc.clone()));
        c.dispatch(&restored, &[cc(127), cc(127), cc(0), cc(127)])
            .await;
        assert!(
            status.get_untracked().is_empty(),
            "{}",
            status.get_untracked()
        );
        assert_eq!(
            &*commands.borrow(),
            &["project.settings", "project.settings"]
        );
        let state = s.state.get_untracked().unwrap();
        assert_eq!(ordered(&state)[1].gain_db, -90.);
        if real_plugin {
            let meta = crate::plugin_instance::controllable_parameters(
                &audio,
                &s.rack.active_handle("insert").unwrap(),
            )
            .await
            .unwrap()
            .into_iter()
            .find(|p| p.title.eq_ignore_ascii_case("gain"))
            .unwrap();
            assert!((meta.value - meta.max_value).abs() < 0.001);
            assert!(
                state
                    .plugins
                    .iter()
                    .find(|p| p.slot.id == "insert")
                    .unwrap()
                    .state_id
                    > 0
            );
            s.rack
                .release(&audio, &state, s.next_operation())
                .await
                .unwrap();
            audio
                .request(ControlCommand::StopAudioEngine)
                .await
                .unwrap();
        }
        doc.edit(Edit::Save, &state, "save".into()).await.unwrap();
        doc.close(false).await.unwrap();
        let (reopened, saved) = Document::open(path, recovery, Some(OpenMode::Saved))
            .await
            .unwrap();
        assert_eq!(ordered(&saved)[1].gain_db, -90.);
        if real_plugin {
            assert_eq!(
                saved
                    .plugins
                    .iter()
                    .find(|p| p.slot.id == "insert")
                    .unwrap()
                    .control_alias
                    .as_deref(),
                Some("vocal.main")
            );
        }
        let undone = reopened
            .edit(Edit::Undo, &saved, "undo-explicit-edit".into())
            .await
            .unwrap();
        if real_plugin {
            assert!(undone.plugins.iter().all(|p| p.control_alias.is_none()));
        } else {
            assert!(undone.channels.iter().all(|c| c.id != "keys"));
        }
        reopened.close(true).await.unwrap();
    };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(30),async{
        loop{tokio::select!{()=&mut run=>break,()=tokio::time::sleep(Duration::from_millis(3))=>{audio.host.drain_ui_work().unwrap();}}}
    }).await.unwrap();
    audio.host.close();
}
