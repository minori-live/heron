use super::*;
use heron_audio_host::mock::{self, MockStreamFaultKind};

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
