use super::*;
use crate::{audio::AudioSession, document::Document};
use heron_project_document::OpenMode;
use std::io::Write;

#[tokio::test(flavor = "current_thread")]
async fn rendered_track_reopens_from_one_file_and_edits_restore_the_source() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let audio = AudioSession::start().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let wav = temp.path().join("Original.wav");
    let mut original = std::fs::File::create(&wav).unwrap();
    // 512 mono 48 kHz PCM frames at half scale.
    original.write_all(b"RIFF\x24\x04\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x80\xbb\x00\x00\x00\x77\x01\x00\x02\x00\x10\x00data\x00\x04\x00\x00").unwrap();
    original.write_all(&[0u8, 64].repeat(512)).unwrap();
    drop(original);
    let (doc, state) = Document::open(
        temp.path().join("session.hrs"),
        temp.path().join("work"),
        None,
    )
    .await
    .unwrap();
    let run = async {
        let state = doc
            .edit(
                Edit::Import(wav, Default::default()),
                &state,
                "asset".into(),
            )
            .await
            .unwrap();
        let state = doc
            .edit(
                Edit::Place {
                    asset_id: state.assets[0].id.clone(),
                    channel_id: "audio-1".into(),
                    start_frame: 200,
                },
                &state,
                "place".into(),
            )
            .await
            .unwrap();
        let graph = arrangement::graph(&state, 48_000).unwrap();
        let (first, last) = source_range(&graph, "audio-1").unwrap();
        assert_eq!((first, last), (200, 712));
        let rendered = temp.path().join("Freeze.wav");
        let mode = TrackFreezeMode::PreFader;
        let channel = "audio-1".to_owned();
        let request = TrackFreezeRenderRequest {
            operation_id: "render".into(),
            graph_revision: state.revision as u64,
            graph,
            channel_id: channel.clone(),
            mode,
            start_frame: first,
            end_frame: last,
            output_path: rendered.to_str().unwrap().into(),
        };
        let mut command = ControlCommand::StartTrackFreeze {
            request: Box::new(request),
        };
        loop {
            let ControlResult::TrackFreeze { status } = audio.request(command).await.unwrap()
            else {
                panic!("unexpected freeze reply")
            };
            match status.state {
                BounceJobState::Completed => break,
                BounceJobState::Running => tokio::time::sleep(Duration::from_millis(5)).await,
                _ => panic!("render failed: {:?}", status.error),
            }
            command = ControlCommand::TrackFreezeStatus {
                operation_id: "render".into(),
            };
        }
        let source = FreezeSource {
            fingerprint: fingerprint(&channel, mode, &state.clips, &state.musical, &state.plugins)
                .unwrap(),
            channel,
            mode,
            start_frame: 200,
        };
        let state = doc
            .edit(
                Edit::Freeze {
                    source,
                    path: rendered,
                    control: Default::default(),
                },
                &state,
                "freeze".into(),
            )
            .await
            .unwrap();
        assert_eq!(state.assets.len(), 1);
        let copy = temp.path().join("copy.hrs");
        doc.edit(Edit::SaveCopy(copy.clone()), &state, "copy".into())
            .await
            .unwrap();
        doc.close(true).await.unwrap();
        let (doc, state) = Document::open(copy, temp.path().join("fresh"), Some(OpenMode::Ask))
            .await
            .unwrap();
        let rendered = &state.freezes[0].asset;
        assert_ne!(rendered.id, state.assets[0].id);
        assert_eq!(rendered.frame_count, 512);
        let frozen = playback(&state).unwrap();
        assert_eq!(frozen.clips.len(), 1);
        assert_eq!(frozen.clips[0].asset_id, rendered.id);
        assert_eq!(
            arrangement::graph(&frozen, 48_000).unwrap().clips[0].start_frame,
            200
        );
        let mut changed = state.clips[0].placement.clone();
        changed.start_frame = 480;
        let state = doc
            .edit(
                Edit::Region(state.clips[0].id.clone(), Some(changed)),
                &state,
                "move".into(),
            )
            .await
            .unwrap();
        assert!(matches!(playback(&state).unwrap(), Cow::Borrowed(_)));
        let state = doc
            .edit(Edit::Undo, &state, "undo-move".into())
            .await
            .unwrap();
        assert_eq!(playback(&state).unwrap().clips[0].id, "freeze:audio-1");
        let state = doc
            .edit(Edit::Unfreeze("audio-1".into()), &state, "unfreeze".into())
            .await
            .unwrap();
        assert!(state.freezes.is_empty());
        assert_eq!(playback(&state).unwrap().clips[0].id, "place");
        let state = doc
            .edit(Edit::Undo, &state, "undo-unfreeze".into())
            .await
            .unwrap();
        assert_eq!(playback(&state).unwrap().clips[0].id, "freeze:audio-1");
        doc.close(true).await.unwrap();
    };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(45), async {
        loop { tokio::select! {
            () = &mut run => break,
            () = tokio::time::sleep(Duration::from_millis(2)) => { audio.host.drain_ui_work().unwrap(); }
        }}
    }).await.expect("freeze, reopen and edits should finish");
    audio.host.close();
}
