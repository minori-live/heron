use super::*;
use crate::{editor::Editor, studio::Session};
use heron_dsp_runtime::protocol::{ApplicationCaptureLogicalTarget, ControlResult};
use heron_project_document::TrackInput;
use nsh_core::prelude::signal;

#[test]
fn application_input_survives_reopen_and_reports_unavailable_sources() {
    crate::tasks::run_ui_test(|| application_input(None));
}

#[cfg(windows)]
mod windows;

async fn application_input(fixture: Option<u32>) {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let audio = AudioSession::start().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("app.hrs");
    let (doc, state) = Document::open(path.clone(), root.path().join("recovery"), None)
        .await
        .unwrap();
    let status = signal(String::new());
    let session = Session::new(audio.clone(), Editor::new(audio.clone(), status), status);
    session.document.replace(Some(doc.clone()));
    session.state.set(Some(state.clone()));
    session.seek_to(2400).await.unwrap();
    assert_eq!(crate::studio::timeline::playhead(&session), Some(2400));
    let run = async {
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
        let target = if let Some(pid) = fixture {
            loop {
                let ControlResult::ApplicationCaptureTargets { targets } = audio
                    .request(ControlCommand::ListApplicationCaptureTargets)
                    .await
                    .unwrap()
                else {
                    panic!("no target inventory")
                };
                if let Some(owned) = targets.into_iter().find(|t| {
                    t.process_id == pid
                        && t.logical_target.executable_name == "HeronSilentCaptureFixture.exe"
                }) {
                    break owned.logical_target;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        } else {
            ApplicationCaptureLogicalTarget {
                platform: std::env::consts::OS.into(),
                bundle_identifier: None,
                executable_path: root
                    .path()
                    .join("NoSuchHeronApp")
                    .to_string_lossy()
                    .into_owned(),
                executable_name: "NoSuchHeronApp".into(),
                include_process_tree: true,
            }
        };
        let input = TrackInput {
            first: 13,
            application: Some(target.clone()),
            ..Default::default()
        };
        let mut state = doc
            .edit(
                Edit::Input("audio-1".into(), input.clone()),
                &state,
                "select-app".into(),
            )
            .await
            .unwrap();
        session.state.set(Some(state.clone()));
        for n in 0..2 {
            let graph = arrangement::graph(&state, 48_000).unwrap();
            let channel = graph.channels.iter().find(|c| c.id == "audio-1").unwrap();
            assert_eq!(channel.application_capture.as_ref(), Some(&target));
            assert_eq!(channel.input_source.as_deref(), Some("application"));
            assert_eq!(channel.input_channels, [1, 2]);
            assert!(!channel.input_monitoring && !channel.record_armed);
            if fixture.is_none() {
                let error = session.begin_capture(&doc, &state).await.unwrap_err();
                assert!(error.contains("unavailable"), "{error}");
                assert!(doc.snapshot().await.unwrap().takes.is_empty());
                break;
            }
            let start = 2400 + 9600 * n;
            session.seek_to(start).await.unwrap();
            let capture = session.begin_capture(&doc, &state).await.unwrap();
            session.capture.set(Some(capture));
            loop {
                let ControlResult::ApplicationCaptures { captures } = audio
                    .request(ControlCommand::ApplicationCaptureSnapshot)
                    .await
                    .unwrap()
                else {
                    panic!("no capture snapshot")
                };
                if let Some(c) = captures
                    .iter()
                    .rev()
                    .find(|c| target.matches_application(&c.logical_target))
                {
                    assert_eq!(c.process_id, fixture);
                    assert!(
                        matches!(c.status.as_str(), "inactive" | "capturing"),
                        "process capture failed: {}",
                        c.status
                    );
                    if c.status == "capturing"
                        && audio.host.telemetry().position_frames >= start as u64 + 4096
                    {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            session.finish_capture().await.unwrap();
            state = session.state.get_untracked().unwrap();
            let clip = state
                .clips
                .iter()
                .find(|c| c.placement.start_frame == start)
                .unwrap();
            assert_eq!(clip.placement.channel_id, "audio-1");
            let asset = state.assets.iter().find(|a| a.id == clip.asset_id).unwrap();
            assert_eq!(asset.channels, 2);
            assert!(asset.frame_count >= 4096);
        }
        doc.edit(Edit::Save, &state, "save-app".into())
            .await
            .unwrap();
        doc.close(false).await.unwrap();
        let portable = root.path().join("portable.hrs");
        std::fs::copy(&path, &portable).unwrap();
        let (copy, reopened) =
            Document::open(portable, root.path().join("fresh"), Some(OpenMode::Ask))
                .await
                .unwrap();
        assert_eq!(reopened.inputs["audio-1"], input);
        assert!(reopened.takes.is_empty());
        assert_eq!(reopened.clips.len(), if fixture.is_some() { 2 } else { 0 });
        copy.close(false).await.unwrap();
        audio
            .request(ControlCommand::StopAudioEngine)
            .await
            .unwrap();
    };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(25),async {
        loop { tokio::select!{
            ()=&mut run=>break,
            ()=tokio::time::sleep(Duration::from_millis(2))=>{audio.host.drain_ui_work().unwrap();}
        }}
    }).await.expect("application capture must release both workers");
    audio.host.close();
}
