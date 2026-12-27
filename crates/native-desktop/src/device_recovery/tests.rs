use super::*;
use heron_audio_host::mock::{self, MockStreamFaultKind};
use heron_dsp_runtime::protocol::{AudioDeviceFaultKind, AudioDeviceList};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root_with};

#[derive(Clone, PartialEq, Props)]
pub struct LossProps {
    finalizing: bool,
}

#[component]
fn DeviceLoss(props: LossProps) -> impl IntoElement {
    let device = |name: &str| AudioDevice {
        id: "usb".into(),
        name: name.into(),
        is_default: true,
        default_sample_rate: Some(48_000),
        min_buffer_size: None,
        max_buffer_size: None,
        channel_count: Some(2),
    };
    let original_config = AudioEngineConfig {
        backend: "asio".into(),
        input_device_id: "lost".into(),
        output_device_id: "lost".into(),
        buffer_size: 128,
        session_sample_rate: Some(48_000),
    };
    let draft = Draft::new();
    draft.reset(&original_config);
    let phase = if props.finalizing {
        draft.recording.set(Recording::Finalizing);
        Phase::WaitingForAuthorization
    } else {
        Phase::WaitingForChange
    };
    let state = signal(Some(AudioDeviceRecovery {
        recovery_id: 1,
        revision: 1,
        candidate_revision: 1,
        attempt_generation: 1,
        phase,
        original_config,
        candidates: AudioDeviceList {
            inputs: vec![device("USB input")],
            outputs: vec![device("USB output")],
        },
        lost_directions: vec![],
        fault: AudioDeviceFaultKind::DeviceNotAvailable,
    }));
    when(
        move || state.with(Option::is_some),
        move || {
            recovery_prompt(state, draft, move |keep| {
                if keep {
                    state.set(None);
                } else {
                    // The original device reappeared during the replacement attempt.
                    state.update(|s| s.as_mut().unwrap().phase = Phase::OriginalRestored);
                }
            })
        },
    )
}

fn loss_dialog(finalizing: bool) -> Headless {
    let mut config = EngineConfig::new(windowed_root_with::<DeviceLoss>(move || LossProps {
        finalizing,
    }));
    config.viewport = nsh_core::Size::new(px(840.), px(700.));
    let mut app = Headless::start(config).unwrap();
    app.wait_for("label:Use selected devices").unwrap();
    app
}

#[test]
fn device_loss_blocks_dismissal_and_choices_while_saving_recording() {
    let mut app = loss_dialog(true);
    app.press_key("escape").unwrap();
    app.wait_for("text:Safely saving the recording").unwrap();
    assert_eq!(app.screen().count("label:Close").unwrap(), 0);
    for label in ["Input device", "Output device", "Use selected devices"] {
        assert!(!app.screen().enabled(&format!("label:{label}")).unwrap());
    }
}

#[test]
fn lost_asio_device_needs_explicit_replacement_or_confirmed_restoration() {
    let mut app = loss_dialog(false);
    app.press_key("escape").unwrap();
    assert_eq!(app.screen().count("text:lost — unavailable").unwrap(), 2);
    assert_eq!(
        app.screen().count("label:Keep restored devices").unwrap(),
        0
    );
    assert!(!app.screen().enabled("label:Use selected devices").unwrap());
    app.press("label:Input device").unwrap();
    app.press("text:USB input").unwrap();
    app.wait_for("text:USB output").unwrap();
    app.press("label:Use selected devices").unwrap();
    app.wait_for("label:Keep restored devices").unwrap();
    app.wait_for("text:USB output").unwrap();
    app.press("label:Keep restored devices").unwrap();
    app.wait_for_gone("label:Use selected devices", Duration::from_secs(2))
        .unwrap();
}

async fn wait_for(audio: &AudioSession, phase: Phase) -> AudioDeviceRecovery {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Some(s) = recovery_command(audio, ControlCommand::DeviceRecoverySnapshot)
                .await
                .unwrap()
                && s.phase == phase
            {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("backend did not reach the requested recovery phase")
}

#[tokio::test(flavor = "current_thread")]
async fn real_mock_stream_requires_confirmation_and_can_switch_to_distinct_input_and_output() {
    let _guard = crate::audio::TEST_DEVICE.lock().await;
    mock::reset_mock_device_control();
    let audio = AudioSession::start().unwrap();
    let duplex = "custom:mock-duplex";
    let config = AudioEngineConfig {
        backend: "mock".into(),
        input_device_id: duplex.into(),
        output_device_id: duplex.into(),
        buffer_size: 128,
        session_sample_rate: Some(48_000),
    };
    assert!(
        matches!(audio.request(ControlCommand::StartAudioEngine{config:config.clone()}).await.unwrap(), ControlResult::AudioRuntime {runtime} if runtime.state=="running")
    );
    mock::trigger_mock_stream_error(false, MockStreamFaultKind::DeviceNotAvailable);
    let first = wait_for(&audio, Phase::WaitingForAuthorization).await;
    recovery_command(
        &audio,
        ControlCommand::AuthorizeDeviceRecovery {
            recovery_id: first.recovery_id,
        },
    )
    .await
    .unwrap();
    wait_for(&audio, Phase::OriginalRestored).await;
    assert!(
        recovery_command(
            &audio,
            ControlCommand::KeepRestoredDevice {
                recovery_id: first.recovery_id
            }
        )
        .await
        .unwrap()
        .is_none()
    );

    assert!(mock::set_mock_device_available(duplex, false));
    mock::trigger_mock_stream_error(true, MockStreamFaultKind::DeviceNotAvailable);
    let next = wait_for(&audio, Phase::WaitingForAuthorization).await;
    assert_ne!(next.recovery_id, first.recovery_id);
    assert!(
        recovery_command(
            &audio,
            ControlCommand::KeepRestoredDevice {
                recovery_id: first.recovery_id
            }
        )
        .await
        .is_err()
    );
    recovery_command(
        &audio,
        ControlCommand::AuthorizeDeviceRecovery {
            recovery_id: next.recovery_id,
        },
    )
    .await
    .unwrap();
    let state = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let state = wait_for(&audio, Phase::WaitingForChange).await;
            if state.candidate_revision > 0 {
                break state;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(!valid_selection(
        &state.candidates.inputs,
        &state.candidates.outputs,
        &config
    ));
    let replacement = AudioEngineConfig {
        input_device_id: "custom:mock-input".into(),
        output_device_id: "custom:mock-output".into(),
        ..config
    };
    assert!(valid_selection(
        &state.candidates.inputs,
        &state.candidates.outputs,
        &replacement
    ));
    assert!(
        recovery_command(
            &audio,
            ControlCommand::SelectDeviceRecovery {
                recovery_id: state.recovery_id,
                config: replacement
            }
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        matches!(audio.request(ControlCommand::AudioEngineSnapshot).await.unwrap(),ControlResult::AudioRuntime{runtime} if runtime.state=="running")
    );
    audio
        .request(ControlCommand::StopAudioEngine)
        .await
        .unwrap();
    audio.host.close_and_wait().unwrap();
    mock::reset_mock_device_control();
}
