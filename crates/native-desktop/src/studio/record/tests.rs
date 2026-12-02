use crate::{
    arrangement,
    audio::AudioSession,
    document::{Document, Edit},
};
use heron_dsp_runtime::protocol::{AudioEngineConfig, ControlCommand, ControlResult};
use heron_project_document::OpenMode;
use std::{io::Write, time::Duration};

fn loopback_source(path: &std::path::Path) {
    let mut wav = std::fs::File::create(path).unwrap();
    let frames = 24_000u32;
    let length = frames * 4;
    wav.write_all(b"RIFF").unwrap();
    wav.write_all(&(36 + length).to_le_bytes()).unwrap();
    wav.write_all(b"WAVEfmt \x10\x00\x00\x00\x01\x00\x02\x00\x80\xbb\x00\x00\x00\xee\x02\x00\x04\x00\x10\x00data").unwrap();
    wav.write_all(&length.to_le_bytes()).unwrap();
    wav.write_all(&[0u8, 32, 0, 192].repeat(frames as usize))
        .unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn input_capture_is_placed_at_its_reserved_position_and_published_with_the_project() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let audio = AudioSession::start().unwrap();
    let root = tempfile::tempdir().unwrap();
    let work = root.path().join("work");
    let path = root.path().join("record.hrs");
    let (doc, state) = Document::open(path.clone(), work.clone(), None)
        .await
        .unwrap();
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
        let reference = root.path().join("Reference.wav");
        loopback_source(&reference);
        let state = doc
            .edit(
                Edit::Import(reference, Default::default()),
                &state,
                "import".into(),
            )
            .await
            .unwrap();
        let state = doc
            .edit(
                Edit::Place {
                    asset_id: state.assets[0].id.clone(),
                    channel_id: "audio-1".into(),
                    start_frame: 0,
                },
                &state,
                "source".into(),
            )
            .await
            .unwrap();
        let start = 4_800;
        audio.position_transport("seek", Some(start)).await.unwrap();
        let state = doc
            .edit(
                Edit::ReserveTake {
                    channel: "audio-1".into(),
                    start,
                    rate: 48_000,
                    channels: 2,
                },
                &state,
                "capture".into(),
            )
            .await
            .unwrap();
        let journal = &state.takes[0];
        let mut armed = state.clone();
        armed.armed_audio = Some((journal.take.channel.clone(), journal.take.channels));
        arrangement::deploy_graph(
            &audio,
            arrangement::graph(&armed, 48_000).unwrap(),
            "capture-project".into(),
            "deploy".into(),
        )
        .await
        .unwrap();
        assert!(matches!(
            audio
                .request(ControlCommand::StartRecording {
                    config: journal.recording_config(start).unwrap()
                })
                .await
                .unwrap(),
            ControlResult::Accepted
        ));
        audio.transport("record").await.unwrap();
        while audio.host.telemetry().position_frames < start as u64 + 8_192 {
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        audio.transport("stop").await.unwrap();
        let ControlResult::RecordingStopped { recording } =
            audio.request(ControlCommand::StopRecording).await.unwrap()
        else {
            panic!("recorder did not stop")
        };
        assert!(recording.frame_count > 0);
        let state = doc
            .edit(
                Edit::FinishTake {
                    id: journal.take.id.clone(),
                    repair: false,
                },
                &state,
                "finish".into(),
            )
            .await
            .unwrap();
        let captured = state
            .assets
            .iter()
            .find(|a| a.name.starts_with("Take "))
            .unwrap();
        assert_eq!(captured.frame_count, recording.frame_count as u64);
        let wave = heron_audio_host::engine::media::MediaFile::open(
            &path,
            Some(&arrangement::media_range(captured)),
        )
        .unwrap()
        .open_wave()
        .unwrap();
        let mut frames = vec![0.0f32; (captured.frame_count as usize) * 2];
        wave.reader
            .audio_frame_reader()
            .unwrap()
            .read_frames(&mut frames)
            .unwrap();
        assert!(
            frames.chunks_exact(2).any(|p| p[0] > 0.1 && p[1] < -0.2),
            "the recorder must receive the distinct left and right loopback signals"
        );
        doc.edit(Edit::Save, &state, "save".into()).await.unwrap();
        doc.close(false).await.unwrap();
        audio
            .request(ControlCommand::StopAudioEngine)
            .await
            .unwrap();
    };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(20),async{
        loop{tokio::select!{
            ()=&mut run=>break,
            ()=tokio::time::sleep(Duration::from_millis(2))=>{audio.host.drain_ui_work().unwrap();}
        }}
    }).await.expect("capture should finish");
    audio.host.close();
    let portable = root.path().join("portable.hrs");
    std::fs::copy(&path, &portable).unwrap();
    let (_, state) = Document::open(portable, root.path().join("fresh"), Some(OpenMode::Ask))
        .await
        .unwrap();
    assert!(state.takes.is_empty());
    let captured = state
        .assets
        .iter()
        .find(|a| a.name.starts_with("Take "))
        .unwrap();
    assert_eq!(
        state
            .clips
            .iter()
            .find(|c| c.asset_id == captured.id)
            .unwrap()
            .placement
            .start_frame,
        4_800
    );
}
