use crate::{
    arrangement,
    audio::AudioSession,
    document::{Document, Edit},
};
use heron_dsp_runtime::protocol::{AudioEngineConfig, ControlCommand};
use heron_project_document::OpenMode;
use std::{io::Write, time::Duration};

mod application;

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

#[test]
fn armed_audio_tracks_record_distinct_loopback_inputs_and_reopen_together() {
    crate::tasks::run_ui_test(run_loopback);
}

async fn run_loopback() {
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
        let mut state = state;
        for (id, first) in [("left", 1), ("right", 2)] {
            state = doc
                .edit(
                    Edit::AddChannel {
                        id: id.into(),
                        name: id.into(),
                        kind: "audio".into(),
                    },
                    &state,
                    format!("add-{id}"),
                )
                .await
                .unwrap();
            state = doc
                .edit(
                    Edit::Input(
                        id.into(),
                        heron_project_document::TrackInput {
                            first,
                            stereo: false,
                            monitoring: false,
                            armed: true,
                            ..Default::default()
                        },
                    ),
                    &state,
                    format!("arm-{id}"),
                )
                .await
                .unwrap();
        }
        let status = nsh_core::prelude::signal(String::new());
        let editor = crate::editor::Editor::new(audio.clone(), status);
        let session = super::Session::new(audio.clone(), editor, status);
        session.document.replace(Some(doc.clone()));
        session.state.set(Some(state.clone()));
        let start = 4_800;
        session.seek_to(start).await.unwrap();
        let capture = session.begin_capture(&doc, &state).await.unwrap();
        assert_eq!(capture.audio_ids.len(), 2);
        let path_to_capture = capture.audio_path.as_ref().unwrap().clone();
        assert!(path_to_capture.is_file());
        session.capture.set(Some(capture));
        while audio.host.telemetry().position_frames < start as u64 + 8192 {
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        session.finish_capture().await.unwrap();
        let state = session.state.get_untracked().unwrap();
        let recorded = state
            .clips
            .iter()
            .filter(|c| c.placement.start_frame == start)
            .collect::<Vec<_>>();
        assert_eq!(recorded.len(), 2);
        let mut counts = vec![];
        for clip in recorded {
            let captured = state.assets.iter().find(|a| a.id == clip.asset_id).unwrap();
            assert_eq!(captured.channels, 1);
            counts.push(captured.frame_count);
            let wave = heron_audio_host::engine::media::MediaFile::open(
                &path,
                Some(&arrangement::media_range(captured)),
            )
            .unwrap()
            .open_wave()
            .unwrap();
            let mut samples = vec![0f32; captured.frame_count as usize];
            wave.reader
                .audio_frame_reader()
                .unwrap()
                .read_frames(&mut samples)
                .unwrap();
            // Device latency and sinc ringing affect the transition from silence.
            // The middle half carries the constant reference on both input lanes.
            let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
            let average = middle.iter().sum::<f32>() / middle.len() as f32;
            match clip.placement.channel_id.as_str() {
                "left" => assert!((average - 0.25).abs() < 0.025, "left average {average}"),
                "right" => assert!((average + 0.50).abs() < 0.050, "right average {average}"),
                other => panic!("take went to {other}"),
            }
        }
        assert!(counts[0] > 0 && counts[0] == counts[1]);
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
