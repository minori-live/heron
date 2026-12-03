use super::{runtime, worker::Worker};
use crate::audio::AudioSession;
use heron_dsp_runtime::protocol::{AudioEngineConfig, ControlCommand, ControlResult};
use heron_project_document::{OpenMode, live::*};
use std::collections::BTreeMap;
use std::time::Duration;

#[tokio::test(flavor = "current_thread")]
async fn confirmed_device_patch_cut_and_selected_capture_reopen_from_single_file() {
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let audio = AudioSession::start().unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("Show.hrl");
    let working = fixture.path().join("work");
    let (doc, _) = Worker::open(path.clone(), working.clone(), None)
        .await
        .unwrap();
    let field = Field::Channel {
        id: "audio-1".into(),
        field: ChannelField::GainDb,
    };
    let config = AudioEngineConfig {
        backend: "mock".into(),
        input_device_id: "custom:mock-duplex".into(),
        output_device_id: "custom:mock-duplex".into(),
        buffer_size: 128,
        session_sample_rate: Some(48000),
    };
    let edit = vec![
        LiveEdit::Rig(RigEdit::AddChannel(LiveChannel {
            id: "verb".into(),
            name: "Reverb".into(),
            kind: ChannelKind::Aux,
            output: Some("output-1-2".into()),
        })),
        LiveEdit::Rig(RigEdit::AddSend(LiveSend {
            id: "mix".into(),
            source: "audio-1".into(),
            destination: "verb".into(),
            tap: SendTap::Post,
        })),
        LiveEdit::Rig(RigEdit::Configure(RigConfiguration {
            audio: Some(config.clone()),
            ..Default::default()
        })),
        LiveEdit::Rig(RigEdit::SetHardwareInput {
            channel: "audio-1".into(),
            inputs: vec![1],
        }),
        LiveEdit::AddSet {
            id: "set".into(),
            name: "Set".into(),
        },
        LiveEdit::AddPatch {
            id: "p".into(),
            set: "set".into(),
            name: "Song".into(),
        },
        LiveEdit::SetField {
            layer: "p".into(),
            field: field.clone(),
            value: Some(FieldValue::Scalar(-6.0)),
        },
    ];
    doc.with(move |d| d.edit(0, "setup", &edit)).await.unwrap();
    let show = async {
        let rig = doc.with(|d| d.doc()?.activation("project")).await.unwrap();
        runtime::check_devices(&audio, &rig, &config).await.unwrap();
        runtime::silence(&audio, &rig, "live-test".into(), "silence".into())
            .await
            .unwrap();
        let rate = runtime::start(&audio, config).await.unwrap();
        let mut ids = BTreeMap::new();
        for (generation, layer) in [(1, "project"), (2, "p")] {
            let rig = doc.with(move |d| d.doc()?.activation(layer)).await.unwrap();
            assert_eq!(
                runtime::graph(&rig, rate)
                    .unwrap()
                    .channels
                    .iter()
                    .find(|c| c.id == "audio-1")
                    .unwrap()
                    .input_channels,
                [1]
            );
            runtime::deploy(
                &audio,
                &rig,
                rate,
                "live-test".into(),
                format!("patch-{generation}"),
                &mut ids,
            )
            .await
            .unwrap();
            doc.with(move |d| d.activated(layer.into(), generation, rig.revision))
                .await
                .unwrap();
        }
        assert!(matches!(
            audio
                .request(ControlCommand::CompiledGraphSnapshot)
                .await
                .unwrap(),
            ControlResult::CompiledGraphSnapshot { snapshot: Some(_) }
        ));
        runtime::preview(&audio, &ids, &field, -10.0).await.unwrap();
        let edited = field.clone();
        let state = doc
            .with(move |d| {
                d.observe(edited, FieldValue::Scalar(-10.0))?;
                d.preview()?;
                d.state()
            })
            .await
            .unwrap();
        assert_eq!(
            state.preview,
            [super::worker::CaptureRow {
                field: field.clone(),
                stored: Some(FieldValue::Scalar(-6.0)),
                observed: FieldValue::Scalar(-10.0),
                owner: "p".into()
            }]
        );
        let capture = CaptureSelection {
            field: field.clone(),
            destination: "p".into(),
        };
        doc.with(move |d| d.capture(vec![capture], "capture".into()))
            .await
            .unwrap();
        runtime::stop(&audio).await.unwrap();
        runtime::silence(&audio, &rig, "live-test".into(), "reset".into())
            .await
            .unwrap();
        doc.with(|d| {
            d.stop(false)?;
            d.save()?;
            d.discard()
        })
        .await
        .unwrap();
    };
    tokio::pin!(show);
    tokio::time::timeout(Duration::from_secs(20),async {
        loop {
            tokio::select!{
                ()=&mut show=>break,
                ()=tokio::time::sleep(Duration::from_millis(2))=>{audio.host.drain_ui_work().unwrap();}
            }
        }
    }).await.expect("embedded host should acknowledge the candidate");
    audio.host.close();
    let copy = fixture.path().join("Setlist.hrl");
    std::fs::copy(path, &copy).unwrap();
    let (reopened, _) = Worker::open(copy, working, Some(OpenMode::Ask))
        .await
        .unwrap();
    let field = field.clone();
    assert_eq!(
        reopened
            .with(move |d| Ok(d.doc()?.resolve("p", &field)?.unwrap().value))
            .await
            .unwrap(),
        FieldValue::Scalar(-10.0)
    );
}
mod routing;
