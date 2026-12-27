use super::*;
use crate::{audio::AudioSession, live::worker::Worker};
use nsh_core::prelude::signal;
use std::sync::Arc;

#[test]
#[ignore = "requires the pinned bundled Heron Gain VST3"]
fn live_editor_controls_survive_reload_without_promoting_performance_changes() {
    crate::tasks::run_ui_test(|| async {
        let _device = crate::audio::TEST_DEVICE.lock().await;
        let audio = AudioSession::start().unwrap();
        let show = check(audio.clone());
        tokio::pin!(show);
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                tokio::select! {
                    () = &mut show => break,
                    () = tokio::time::sleep(Duration::from_millis(2)) => {
                        audio.host.drain_ui_work().unwrap();
                    }
                }
            }
        })
        .await
        .unwrap();
        audio.host.close();
    });
}

async fn check(audio: Arc<AudioSession>) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("concert.hrl");
    let work = dir.path().join("work");
    let (worker, _) = Worker::open(file.clone(), work.clone(), None)
        .await
        .unwrap();
    let gain = crate::builtin::inventory()
        .unwrap()
        .into_iter()
        .find(|p| p.builtin_id == "live.minori.heron.gain")
        .unwrap();
    let mut locator = gain.portable_locator();
    locator.artifact_path = format!("builtin:{}", gain.builtin_id);
    let state = worker
        .with(move |d| {
            d.edit(
                0,
                "setup",
                &[
                    LiveEdit::AddPlugin {
                        id: "fx".into(),
                        channel: "audio-1".into(),
                        slot: 0,
                        locator,
                    },
                    LiveEdit::AddSet {
                        id: "set".into(),
                        name: "Set".into(),
                    },
                ],
            )?;
            d.state()
        })
        .await
        .unwrap();
    let rig = state.rig;
    runtime::load_slot(
        &audio,
        &rig,
        &rig.plugins[0],
        "edit",
        rig.config.sample_rate,
    )
    .await
    .unwrap();
    let gain = plugin_instance::controllable_parameters(&audio, "edit")
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.title.eq_ignore_ascii_case("gain"))
        .unwrap();
    let key = Field::PluginParameter {
        id: "fx".into(),
        key: gain.parameter_key,
    };
    let field = key.clone();
    let state = worker
        .with(move |d| {
            d.edit(
                rig.revision,
                "override",
                &[LiveEdit::SetField {
                    layer: "set".into(),
                    field,
                    value: Some(FieldValue::Scalar(gain.min_value)),
                }],
            )?;
            d.layer = "set".into();
            d.save()?;
            d.state()
        })
        .await
        .unwrap();
    let status = signal(String::new());
    let session = super::super::session(
        audio.clone(),
        crate::editor::Editor::new(audio.clone(), status),
        status,
        signal(true),
        signal(false),
        signal(vec![]),
    );
    session.worker.replace(Some(worker.clone()));
    runtime::apply_parameters(&audio, &state.rig, "fx", "edit")
        .await
        .unwrap();
    let (baseline, _) = Baseline::read(&session, &state.rig, "fx", "edit")
        .await
        .unwrap();
    session.state.set(Some(state));
    session.editing.replace(Some(Rc::new(Lease {
        slot: "fx".into(),
        instance: "edit".into(),
        running: false,
        baseline: RefCell::new(baseline),
    })));
    session.capture_edit().await.unwrap();
    assert!(!session.current().unwrap().dirty);
    let ids = BTreeMap::from([("fx".into(), "edit".into())]);
    runtime::preview(&audio, &ids, &key, gain.max_value)
        .await
        .unwrap();
    session.finish_editor().await.unwrap();
    let state_key = Field::PluginState { id: "fx".into() };
    let edited = session.current().unwrap();
    assert_eq!(edited.rig.fields[&state_key].owner, "project");
    assert_eq!(edited.rig.fields[&key].owner, "set");
    assert!((edited.rig.scalar(&key).unwrap() - gain.max_value).abs() < 0.001);
    worker
        .with(|d| {
            d.save()?;
            d.discard()
        })
        .await
        .unwrap();
    let (doc, state) = Worker::open(file, work, Some(heron_project_document::OpenMode::Saved))
        .await
        .unwrap();
    let rig = state.rig;
    runtime::load_slot(
        &audio,
        &rig,
        &rig.plugins[0],
        "perform",
        rig.config.sample_rate,
    )
    .await
    .unwrap();
    let (baseline, _) = Baseline::read(&session, &rig, "fx", "perform")
        .await
        .unwrap();
    let heard = plugin_instance::controllable_parameters(&audio, "perform")
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.title.eq_ignore_ascii_case("gain"))
        .unwrap();
    assert!((heard.value - gain.max_value).abs() < 0.001);
    let active = doc
        .with(move |d| {
            d.activated("project".into(), 1, rig.revision)?;
            d.state()
        })
        .await
        .unwrap();
    session.worker.replace(Some(doc.clone()));
    session.state.set(Some(active));
    session
        .active_ids
        .borrow_mut()
        .insert("fx".into(), "perform".into());
    session.editing.replace(Some(Rc::new(Lease {
        slot: "fx".into(),
        instance: "perform".into(),
        running: true,
        baseline: RefCell::new(baseline),
    })));
    let ids = session.active_ids.borrow().clone();
    runtime::preview(&audio, &ids, &key, gain.min_value)
        .await
        .unwrap();
    session.capture_edit().await.unwrap();
    assert_eq!(session.current().unwrap().pending, 0);
    session.finish_editor().await.unwrap();
    assert!(!session.current().unwrap().dirty);
    assert_eq!(session.current().unwrap().pending, 1);
    plugin_instance::unload(&audio, "perform").await.unwrap();
    doc.with(|d| {
        d.stop(true)?;
        d.discard()
    })
    .await
    .unwrap();
}
