use super::*;
use crate::document::Document;
use heron_dsp_runtime::protocol::AudioEngineConfig;
use heron_project_document::OpenMode;
use std::{path::PathBuf, time::Duration};

#[tokio::test(flavor = "current_thread")]
#[ignore = "operator-selected output hardware and a locally generated 16-track fixture"]
async fn multitrack_device_playback() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let project = PathBuf::from(std::env::var_os("HERON_BENCH_PROJECT").expect("fixture path"));
    let preferences = std::env::var_os("HERON_BENCH_DEVICE").expect("audio-device.json path");
    let config: AudioEngineConfig =
        serde_json::from_slice(&std::fs::read(preferences).unwrap()).unwrap();
    let recovery = tempfile::tempdir().unwrap();
    let (doc, state) = Document::open(project, recovery.path().into(), Some(OpenMode::Saved))
        .await
        .unwrap();
    assert_eq!(state.clips.len(), 16);
    let audio = AudioSession::start().unwrap();
    let metrics = || async {
        let ControlResult::AudioRuntime { runtime } = audio
            .request(ControlCommand::AudioEngineSnapshot)
            .await
            .unwrap()
        else {
            panic!("missing runtime")
        };
        let t = audio.host.telemetry();
        println!(
            "position={} callbacks={} xruns={} rate={:?} output_frames={:?}",
            t.position_frames,
            t.callback_generation,
            runtime.xruns,
            runtime.output_sample_rate,
            runtime.output_buffer_size
        );
        (t.position_frames, t.callback_generation)
    };
    let run = async {
        audio
            .request(ControlCommand::StartAudioEngine { config })
            .await
            .unwrap();
        let rate = audio.host.telemetry().sample_rate;
        deploy_graph(
            &audio,
            graph(&state, rate).unwrap(),
            "acceptance".into(),
            "play-layout".into(),
        )
        .await
        .unwrap();
        metrics().await;
        audio.transport("play").await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let start = metrics().await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        let end = metrics().await;
        assert!(
            end.0 > start.0 && end.1 > start.1,
            "device transport must advance"
        );
        audio.transport("stop").await.unwrap();
        audio
            .request(ControlCommand::StopAudioEngine)
            .await
            .unwrap();
        doc.close(false).await.unwrap();
    };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            tokio::select! {
                () = &mut run => break,
                () = tokio::time::sleep(Duration::from_millis(4)) => { audio.host.drain_ui_work().unwrap(); }
            }
        }
    }).await.expect("device acceptance timed out");
    audio.host.close();
}
