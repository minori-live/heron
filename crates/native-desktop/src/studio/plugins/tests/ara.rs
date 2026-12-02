use super::*;
use std::{fs, path::Path};

fn wave(path: &Path, level: i16) {
    let mut samples = Vec::new();
    for _ in 0..4800 {
        samples.extend_from_slice(&level.to_le_bytes());
    }
    let length = samples.len() as u32;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + length).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(48000_u32.to_le_bytes());
    bytes.extend(96000_u32.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(length.to_le_bytes());
    bytes.extend(samples);
    fs::write(path, bytes).unwrap();
}

fn sample(bytes: &[u8], frame: usize) -> f32 {
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        if &bytes[offset..offset + 4] == b"data" {
            let start = offset + 8 + frame * 8;
            return f32::from_le_bytes(bytes[start..start + 4].try_into().unwrap());
        }
        offset += 8 + size.next_multiple_of(2);
    }
    panic!("missing bounce audio");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "requires the Celemony ARA SDK reference VST3 plug-in and the desktop probe"]
async fn reopened_ara_archive_bounces_both_sources_from_private_offline_graph() {
    let Some(plugin) = std::env::var_os("HERON_TEST_ARA_PLUGIN") else {
        return;
    };
    let probe = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug")
        .join(format!("heron-vst3-probe{}", std::env::consts::EXE_SUFFIX));
    let class = crate::editor::probe_with(Path::new(&plugin), &probe)
        .unwrap()
        .into_iter()
        .find(|class| class.ara.is_some())
        .expect("missing ARA factory for selected class");
    let factory = class.ara.unwrap().factory_class_id;
    let _device = crate::audio::TEST_DEVICE.lock().await;
    let audio = AudioSession::start().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let recovery = temp.path().join("recovery");
    let (doc, mut state) = Document::open(temp.path().join("mix.hrs"), recovery.clone(), None)
        .await
        .unwrap();
    for (index, level) in [8192, -16384].into_iter().enumerate() {
        let wav = temp.path().join(format!("take-{index}.wav"));
        wave(&wav, level);
        let previous = state.assets.clone();
        state = doc
            .edit(
                Edit::Import(wav.clone(), Default::default()),
                &state,
                format!("import-{index}"),
            )
            .await
            .unwrap();
        fs::remove_file(wav).unwrap();
        let asset = state
            .assets
            .iter()
            .find(|a| !previous.iter().any(|p| p.id == a.id))
            .unwrap();
        state = doc
            .edit(
                Edit::Place {
                    asset_id: asset.id.clone(),
                    channel_id: "audio-1".into(),
                    start_frame: index as i64 * 4800,
                },
                &state,
                format!("place-{index}"),
            )
            .await
            .unwrap();
    }
    let slot = PluginSlot {
        id: "ara".into(),
        channel: "audio-1".into(),
        name: class.name,
        slot: 0,
        instrument: false,
        locator: PluginLocator {
            format: PluginFormat::Vst3,
            artifact_path: plugin.into_string().unwrap(),
            native_id: class.class_id,
        },
        builtin: None,
        ara_factory_class_id: Some(factory.clone()),
        audio: Default::default(),
    };
    state = doc
        .edit(Edit::Plugin(PluginEdit::Add(slot)), &state, "slot".into())
        .await
        .unwrap();
    let rack = Rack::default();
    let run =
        async {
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
            rack.deploy(&audio, &doc, &state, "live".into())
                .await
                .unwrap();
            rack.capture(&audio, &doc, &mut state, "capture".into())
                .await
                .unwrap();
            let archive = doc
                .plugin_state("ara".into(), state.revision)
                .await
                .unwrap();
            assert!(
                archive.chunks.iter().any(|c| c.key == "ara-document"
                    && c.bytes.as_inline().is_some_and(|b| !b.is_empty()))
            );
            let copy = temp.path().join("moved.hrs");
            doc.edit(Edit::SaveCopy(copy.clone()), &state, "copy".into())
                .await
                .unwrap();
            rack.release(&audio, &state, "release".into())
                .await
                .unwrap();
            doc.close(true).await.unwrap();
            let (doc, state) = Document::open(copy, recovery, Some(OpenMode::Ask))
                .await
                .unwrap();
            assert_eq!(
                state.plugins[0].slot.ara_factory_class_id.as_deref(),
                Some(factory.as_str())
            );
            assert_eq!(
                doc.plugin_state("ara".into(), state.revision)
                    .await
                    .unwrap(),
                archive
            );
            rack.deploy(&audio, &doc, &state, "restore".into())
                .await
                .unwrap();
            let mut graph = arrangement::graph(&state, 48_000).unwrap();
            let mut offline = rack
                .prepare(&audio, &doc, &state, 48_000, "export".into())
                .await
                .unwrap();
            graph.plugins = std::mem::take(&mut offline.plugins);
            let output = temp.path().join("bounce.wav");
            let mut command = ControlCommand::StartBounceOutput {
                request: Box::new(BounceOutputRenderRequest {
                    operation_id: "bounce".into(),
                    graph_revision: state.revision as u64,
                    target_sample_rate: 48_000,
                    graph,
                    output_channel_id: "output-1-2".into(),
                    start_frame: 0,
                    end_frame: 9600,
                    channel_mode: BounceChannelMode::Stereo,
                    include_tail: false,
                    encoding: BounceEncoding::WavFloat,
                    normalization: BounceNormalization::Off,
                    scratch_path: temp.path().join("scratch").to_str().unwrap().into(),
                    encoded_path: output.to_str().unwrap().into(),
                }),
            };
            loop {
                let ControlResult::BounceOutput { status } = audio.request(command).await.unwrap()
                else {
                    panic!("missing bounce status")
                };
                if status.state == BounceJobState::Completed {
                    break;
                }
                assert_eq!(status.state, BounceJobState::Running, "{status:?}");
                tokio::time::sleep(Duration::from_millis(6)).await;
                command = ControlCommand::BounceOutputStatus {
                    operation_id: "bounce".into(),
                };
            }
            let bytes = fs::read(output).unwrap();
            let (first, second) = (sample(&bytes, 2400), sample(&bytes, 7200));
            assert!(
                first > 0.1 && second < -0.2 && (second / first + 2.).abs() < 0.001,
                "wrong ARA sources {first}, {second}"
            );
            rack.retire(&audio, &mut offline).await.unwrap();
            rack.release(&audio, &state, "close".into()).await.unwrap();
            doc.close(true).await.unwrap();
        };
    tokio::pin!(run);
    tokio::time::timeout(Duration::from_secs(60),async {
        loop { tokio::select!{ () = &mut run => break, () = tokio::time::sleep(Duration::from_millis(2))=>{audio.host.drain_ui_work().unwrap();} } }
    }).await.expect("timed out waiting for a native ARA job");
    audio.host.close_and_wait().unwrap();
}
