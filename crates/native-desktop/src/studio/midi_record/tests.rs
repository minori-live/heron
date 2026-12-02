use crate::{
    arrangement,
    audio::AudioSession,
    document::{Document, Edit},
    editor::Editor,
    studio::Session,
};
use heron_dsp_runtime::protocol::{AudioEngineConfig, ControlCommand, ControlResult};
use heron_project_document::{MidiTrackInput, OpenMode, TrackInput};
use nsh_core::prelude::signal;
use std::{collections::BTreeSet, time::Duration};

#[test]
fn mixed_recording_uses_one_transport_for_audio_and_two_filtered_midi_tracks() {
    crate::tasks::run_ui_test(run_mixed);
}

async fn run_mixed() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("mixed.hrs");
    let (doc, mut state) = Document::open(path.clone(), root.path().join("recovery"), None)
        .await
        .unwrap();
    state = doc
        .edit(
            Edit::Input(
                "audio-1".into(),
                TrackInput {
                    armed: true,
                    ..Default::default()
                },
            ),
            &state,
            "arm-audio".into(),
        )
        .await
        .unwrap();
    for (ch, id) in [(0, "keys"), (1, "bass")] {
        state = doc
            .edit(
                Edit::AddChannel {
                    id: id.into(),
                    name: id.into(),
                    kind: "instrument".into(),
                },
                &state,
                format!("add-{id}"),
            )
            .await
            .unwrap();
        let input = MidiTrackInput {
            armed: true,
            port_id: Some(format!("test-{id}")),
            port_name: Some(id.into()),
            channel: Some(ch),
        };
        state = doc
            .edit(
                Edit::MidiInput(id.into(), input),
                &state,
                format!("route-{id}"),
            )
            .await
            .unwrap();
    }
    let audio = AudioSession::start().unwrap();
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
        let status = signal(String::new());
        let session = Session::new(audio.clone(), Editor::new(audio.clone(), status), status);
        session.document.replace(Some(doc.clone()));
        session.state.set(Some(state.clone()));
        session.seek_to(4800).await.unwrap();
        let capture = session.begin_capture(&doc, &state).await.unwrap();
        session.capture.set(Some(capture));
        let recording = session.state.get_untracked().unwrap();
        assert_eq!(recording.midi_takes.len(), 2);
        assert_eq!(recording.takes.len(), 1);
        for take in &recording.midi_takes {
            assert!(std::path::Path::new(&take.recording.path).is_file());
            assert_eq!(
                take.recording.port_id,
                Some(format!("test-{}", take.recording.track_id))
            );
        }
        let graph = arrangement::graph(&recording, 48000).unwrap();
        for (id, ch) in [("keys", 0), ("bass", 1)] {
            let instrument = graph.channels.iter().find(|c| c.id == id).unwrap();
            assert!(instrument.record_armed && instrument.input_monitoring);
            assert_eq!(instrument.midi_input_channel, Some(ch));
        }
        while audio.host.telemetry().position_frames < 4800 + 2048 {
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        let ControlResult::MidiInputSnapshot { midi_input } = audio
            .request(ControlCommand::MidiInputSnapshot)
            .await
            .unwrap()
        else {
            panic!("missing MIDI input snapshot")
        };
        assert_eq!(midi_input.recording_preview.unwrap().takes.len(), 2);
        session.finish_capture().await.unwrap();
        let captured = session.state.get_untracked().unwrap();
        assert!(captured.midi_takes.iter().all(|t| t.placed));
        assert_eq!(captured.clips[0].placement.start_frame, 4800);
        let parts: BTreeSet<_> = captured
            .musical
            .midi_clips
            .iter()
            .map(|c| (c.channel_id.as_str(), c.start_tick))
            .collect();
        assert_eq!(parts, BTreeSet::from([("bass", 192), ("keys", 192)]));
        assert!(
            session.capture.get_untracked().is_none()
                && session.midi_capture.get_untracked().is_empty()
        );
        let graph = arrangement::graph(&captured, 48000).unwrap();
        assert!(graph.channels.iter().all(|c| !c.record_armed));
        doc.edit(Edit::Save, &captured, "save-mixed".into())
            .await
            .unwrap();
        doc.close(false).await.unwrap();
        audio
            .request(ControlCommand::StopAudioEngine)
            .await
            .unwrap();
    };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(20),async {
        loop {tokio::select! {
            ()=&mut run=>break,
            ()=tokio::time::sleep(Duration::from_millis(4))=>{audio.host.drain_ui_work().unwrap();}
        }}
    }).await.unwrap();
    audio.host.close();
    let (_, reopened) = Document::open(path, root.path().join("fresh"), Some(OpenMode::Saved))
        .await
        .unwrap();
    assert_eq!(reopened.clips.len(), 1);
    assert_eq!(reopened.musical.midi_clips.len(), 2);
    assert!(reopened.takes.is_empty() && reopened.midi_takes.is_empty());
}
