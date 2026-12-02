use super::*;
use std::collections::HashMap;
use std::time::Instant;

fn recovery_config() -> AudioEngineConfig {
    AudioEngineConfig {
        backend: "mock".to_owned(),
        input_device_id: "custom:mock-duplex".to_owned(),
        output_device_id: "custom:mock-duplex".to_owned(),
        buffer_size: 128,
        session_sample_rate: Some(48_000),
    }
}

fn inject_fault(
    engine: &AudioEngine,
    incarnation: u64,
    direction: AudioStreamDirection,
    kind: AudioDeviceFaultKind,
) {
    engine
        .current_stream_incarnation
        .store(incarnation, Ordering::Release);
    *engine.current_audio_config.lock().unwrap() = Some(recovery_config());
    engine
        .device_fault_sender
        .try_send(super::super::DeviceFaultSignal {
            stream_incarnation: incarnation,
            direction,
            kind,
        })
        .unwrap();
}

#[test]
fn recovery_merges_duplicate_directions_and_ignores_old_streams() {
    let _guard = GRAPH_TEST_LOCK.lock().unwrap();
    crate::mock::reset_mock_device_control();
    let engine = AudioEngine::new();
    inject_fault(
        &engine,
        7,
        AudioStreamDirection::Input,
        AudioDeviceFaultKind::DeviceNotAvailable,
    );
    engine
        .device_fault_sender
        .try_send(super::super::DeviceFaultSignal {
            stream_incarnation: 6,
            direction: AudioStreamDirection::Output,
            kind: AudioDeviceFaultKind::BackendError,
        })
        .unwrap();
    engine
        .device_fault_sender
        .try_send(super::super::DeviceFaultSignal {
            stream_incarnation: 7,
            direction: AudioStreamDirection::Output,
            kind: AudioDeviceFaultKind::StreamInvalidated,
        })
        .unwrap();

    assert!(engine.observe_device_faults());
    let recovery = engine.device_recovery_snapshot().unwrap();
    assert!(
        recovery
            .lost_directions
            .contains(&AudioStreamDirection::Input)
    );
    assert!(
        recovery
            .lost_directions
            .contains(&AudioStreamDirection::Output)
    );
    assert_eq!(recovery.fault, AudioDeviceFaultKind::StreamInvalidated);
    assert_eq!(
        recovery.phase,
        AudioDeviceRecoveryPhase::WaitingForAuthorization
    );
}

#[test]
fn authorized_recovery_restores_original_and_requires_explicit_keep() {
    let _guard = GRAPH_TEST_LOCK.lock().unwrap();
    crate::mock::reset_mock_device_control();
    let engine = AudioEngine::new();
    inject_fault(
        &engine,
        11,
        AudioStreamDirection::Output,
        AudioDeviceFaultKind::DeviceNotAvailable,
    );
    engine.observe_device_faults();
    let recovery_id = engine.device_recovery_snapshot().unwrap().recovery_id;

    engine.authorize_device_recovery(recovery_id).unwrap();
    assert!(engine.poll_device_recovery());
    assert_eq!(
        engine.device_recovery_snapshot().unwrap().phase,
        AudioDeviceRecoveryPhase::OriginalRestored
    );
    assert_eq!(engine.audio_engine_snapshot().unwrap().state, "running");

    engine.keep_restored_device(recovery_id).unwrap();
    assert!(engine.device_recovery_snapshot().is_none());
    engine.stop_audio_engine().unwrap();
}

#[test]
fn explicit_selection_supersedes_the_recovery_generation() {
    let _guard = GRAPH_TEST_LOCK.lock().unwrap();
    crate::mock::reset_mock_device_control();
    let engine = AudioEngine::new();
    inject_fault(
        &engine,
        17,
        AudioStreamDirection::Input,
        AudioDeviceFaultKind::DeviceBusy,
    );
    engine.observe_device_faults();
    let recovery_id = engine.device_recovery_snapshot().unwrap().recovery_id;
    engine.authorize_device_recovery(recovery_id).unwrap();

    let runtime = engine
        .select_recovery_device(recovery_id, recovery_config())
        .unwrap();
    assert_eq!(runtime.state, "running");
    assert!(engine.device_recovery_snapshot().is_none());
    engine.stop_audio_engine().unwrap();
}

#[test]
fn recovery_poll_does_not_supersede_an_in_flight_explicit_selection() {
    let _guard = GRAPH_TEST_LOCK.lock().unwrap();
    crate::mock::reset_mock_device_control();
    let engine = Arc::new(AudioEngine::new());
    inject_fault(
        &engine,
        19,
        AudioStreamDirection::Output,
        AudioDeviceFaultKind::DeviceNotAvailable,
    );
    engine.observe_device_faults();
    let recovery_id = engine.device_recovery_snapshot().unwrap().recovery_id;
    engine.authorize_device_recovery(recovery_id).unwrap();

    let transition = engine.runtime_transition.lock().unwrap();
    let selecting_engine = Arc::clone(&engine);
    let selection = thread::spawn(move || {
        selecting_engine.select_recovery_device(recovery_id, recovery_config())
    });
    let deadline = Instant::now() + Duration::from_millis(250);
    while engine.device_recovery_snapshot().unwrap().phase
        != AudioDeviceRecoveryPhase::ApplyingSelection
        && Instant::now() < deadline
    {
        thread::yield_now();
    }
    let applying = engine.device_recovery_snapshot().unwrap();
    assert_eq!(applying.phase, AudioDeviceRecoveryPhase::ApplyingSelection);

    let polling_engine = Arc::clone(&engine);
    let poll = thread::spawn(move || polling_engine.poll_device_recovery());
    thread::sleep(Duration::from_millis(20));
    let while_polling = engine.device_recovery_snapshot().unwrap();

    drop(transition);
    let selected = selection.join().unwrap();
    assert!(poll.join().unwrap());

    assert_eq!(
        while_polling.phase,
        AudioDeviceRecoveryPhase::ApplyingSelection
    );
    assert_eq!(
        while_polling.attempt_generation,
        applying.attempt_generation
    );
    assert!(selected.is_ok());
    assert!(engine.device_recovery_snapshot().is_none());
    engine.stop_audio_engine().unwrap();
}

#[test]
fn mock_stream_error_callback_opens_recovery_and_dynamic_enumeration_hides_loss() {
    let _guard = GRAPH_TEST_LOCK.lock().unwrap();
    crate::mock::reset_mock_device_control();
    let engine = AudioEngine::new();
    engine.start_audio_engine(recovery_config()).unwrap();
    assert!(crate::mock::set_mock_device_available(
        "custom:mock-duplex",
        false
    ));
    crate::mock::trigger_mock_stream_error(
        false,
        crate::mock::MockStreamFaultKind::DeviceNotAvailable,
    );

    let deadline = std::time::Instant::now() + Duration::from_millis(250);
    while engine.device_recovery_snapshot().is_none() && std::time::Instant::now() < deadline {
        engine.observe_device_faults();
        thread::sleep(Duration::from_millis(2));
    }
    let recovery = engine.device_recovery_snapshot().unwrap();
    assert_eq!(recovery.fault, AudioDeviceFaultKind::DeviceNotAvailable);
    engine
        .authorize_device_recovery(recovery.recovery_id)
        .unwrap();
    engine.poll_device_recovery();
    let recovery = engine.device_recovery_snapshot().unwrap();
    assert_eq!(recovery.phase, AudioDeviceRecoveryPhase::WaitingForChange);
    assert!(
        !recovery
            .candidates
            .outputs
            .iter()
            .any(|device| device.id == "custom:mock-duplex")
    );

    engine.stop_audio_engine().unwrap();
    crate::mock::reset_mock_device_control();
}

#[test]
fn keeps_a_supported_requested_buffer_size() {
    assert_fixed(
        select_buffer_size(&SupportedBufferSize::Range { min: 32, max: 512 }, 64),
        64,
        false,
    );
}

#[test]
fn streams_only_assets_above_the_memory_decode_limit() {
    assert_eq!(
        clip_storage_policy(MEMORY_DECODE_LIMIT_BYTES),
        ClipStoragePolicy::Memory
    );
    assert_eq!(
        clip_storage_policy(MEMORY_DECODE_LIMIT_BYTES + 1),
        ClipStoragePolicy::Streaming
    );
}

#[test]
fn clamps_a_request_outside_the_device_range_to_a_fixed_supported_size() {
    // The clamped size must be requested rather than the driver default, so
    // that the ring buffer and resamplers are sized for the block size the
    // callbacks actually receive.
    assert_fixed(
        select_buffer_size(&SupportedBufferSize::Range { min: 480, max: 480 }, 64),
        480,
        true,
    );
    assert_fixed(
        select_buffer_size(&SupportedBufferSize::Range { min: 32, max: 512 }, 1_024),
        512,
        true,
    );
}

#[test]
fn only_output_stream_xruns_are_user_visible() {
    assert_eq!(
        stream_error_impact(AudioStreamDirection::Input, cpal::ErrorKind::Xrun),
        StreamErrorImpact::Ignore
    );
    assert_eq!(
        stream_error_impact(AudioStreamDirection::Output, cpal::ErrorKind::Xrun),
        StreamErrorImpact::CountXrun
    );
    assert_eq!(
        stream_error_impact(AudioStreamDirection::Output, cpal::ErrorKind::DeviceChanged),
        StreamErrorImpact::Ignore
    );
    assert_eq!(
        stream_error_impact(AudioStreamDirection::Output, cpal::ErrorKind::BackendError),
        StreamErrorImpact::Recover(AudioDeviceFaultKind::BackendError)
    );
}

#[test]
fn heartbeat_does_not_wait_for_the_audio_runtime_lock() {
    let engine = AudioEngine::new();
    let runtime = engine.running.lock().expect("audio runtime lock");

    assert_eq!(engine.heartbeat_snapshot(), (0, "transitioning".to_owned()));

    drop(runtime);
    assert_eq!(engine.heartbeat_snapshot(), (0, "stopped".to_owned()));
}

#[test]
fn matched_loopback_probe_reports_the_synthetic_physical_delay() {
    let measurement = Arc::new(RoundTripLatencyState::new(2, 2, 48_000));
    measurement
        .start(RoundTripLatencyMeasurementRequest {
            input_channel: 2,
            output_channel: 2,
        })
        .unwrap();
    let mut detector = RoundTripInputDetector::new(Arc::clone(&measurement));
    let mut probe = RoundTripOutputProbe::new(Arc::clone(&measurement));

    for frame in 0..2_400 {
        detector.observe(&[0.0, 0.0], frames_to_nanos(frame, 48_000));
    }
    let emitted_at_ns = 1_000_000_000_u64;
    let mut captured_probe = Vec::new();
    for frame in 0..super::LOOPBACK_PROBE.len() {
        let mut output = [0.0, 0.0];
        probe.apply(
            &mut output,
            emitted_at_ns.saturating_add(frames_to_nanos(frame, 48_000)),
        );
        captured_probe.push(output[1]);
    }

    let delayed_frames = 480_usize;
    for frame in 0..delayed_frames {
        detector.observe(
            &[0.0, 0.0],
            emitted_at_ns.saturating_add(frames_to_nanos(frame, 48_000)),
        );
    }
    for (offset, sample) in captured_probe.into_iter().enumerate() {
        detector.observe(
            &[0.0, sample],
            emitted_at_ns.saturating_add(frames_to_nanos(delayed_frames + offset, 48_000)),
        );
    }

    let snapshot = measurement.snapshot();
    assert_eq!(snapshot.status, "complete");
    let latency = snapshot
        .measured_round_trip_latency_ms
        .expect("matched probe should produce latency");
    assert!((latency - 10.0).abs() < 0.02, "{latency}");
}

#[test]
fn sinc_resampler_preserves_all_hardware_input_channels() {
    let ring = HeapRb::new(4_096);
    let (mut producer, consumer) = ring.split();
    for _ in 0..2_048 {
        let mut input = [0.0; MAX_INPUT_CHANNELS];
        input[0] = 0.25;
        input[MAX_INPUT_CHANNELS - 1] = -0.5;
        producer.try_push(input).expect("fixture ring has capacity");
    }
    let mut resampler =
        AdaptiveResampler::new(consumer, 48_000, 48_000, MAX_INPUT_CHANNELS, 1_024, 4_096)
            .expect("resampler configuration is valid");
    let mut output = [0.0; MAX_INPUT_CHANNELS];
    for _ in 0..512 {
        (output, _) = resampler.next_frame();
    }

    assert!((output[0] - 0.25).abs() < 0.01);
    assert!((output[MAX_INPUT_CHANNELS - 1] + 0.5).abs() < 0.01);
}

#[test]
fn native_input_is_converted_to_the_session_rate_without_losing_channels() {
    let ring = HeapRb::new(8_192);
    let (mut producer, consumer) = ring.split();
    for _ in 0..4_096 {
        let mut input = [0.0; MAX_INPUT_CHANNELS];
        for (channel, sample) in input.iter_mut().enumerate() {
            *sample = (channel + 1) as f32 / MAX_INPUT_CHANNELS as f32;
        }
        producer.try_push(input).expect("fixture ring has capacity");
    }
    let mut resampler =
        AdaptiveResampler::new(consumer, 48_000, 44_100, MAX_INPUT_CHANNELS, 2_048, 8_192)
            .expect("resampler configuration is valid");
    let mut output = [0.0; MAX_INPUT_CHANNELS];
    for _ in 0..2_048 {
        (output, _) = resampler.next_frame();
    }

    for (channel, sample) in output.iter().enumerate() {
        let expected = (channel + 1) as f32 / MAX_INPUT_CHANNELS as f32;
        assert!((sample - expected).abs() < 0.01, "channel {channel}");
    }
}

#[test]
fn session_output_converter_bypasses_equal_rates_exactly() {
    let converter = SessionOutputConverter::new(48_000, 48_000, 2).unwrap();
    assert!(matches!(converter, SessionOutputConverter::Bypass));
    assert_eq!(rendered_session_frames(48_000, 48_000, 48_000), 48_000);
}

#[test]
fn session_output_converter_consumes_project_frames_at_44_1_and_96_khz() {
    for session_sample_rate in [44_100_u32, 96_000] {
        let rendered = rendered_session_frames(session_sample_rate, 48_000, 48_000);
        let expected = session_sample_rate as usize;
        assert!(
            rendered.abs_diff(expected) <= OUTPUT_RESAMPLER_FRAMES * 2,
            "{session_sample_rate} Hz rendered {rendered} frames, expected about {expected}"
        );
    }
}

#[test]
fn session_output_converter_requests_session_audio_in_blocks() {
    let mut bypass = SessionOutputConverter::new(48_000, 48_000, 2).unwrap();
    let mut bypass_output = [[0.0; MAX_OUTPUT_CHANNELS]; 128];
    let mut bypass_calls = 0;
    let _ = bypass.render_block(&mut bypass_output, |block| {
        bypass_calls += 1;
        assert_eq!(block.len(), 128);
        false
    });
    assert_eq!(bypass_calls, 1);

    let mut resampled = SessionOutputConverter::new(44_100, 48_000, 2).unwrap();
    let mut resampled_output = [[0.0; MAX_OUTPUT_CHANNELS]; 1_024];
    let mut render_calls = 0;
    let _ = resampled.render_block(&mut resampled_output, |block| {
        render_calls += 1;
        assert!(block.len() > 1);
        block.fill([0.0; MAX_OUTPUT_CHANNELS]);
        false
    });
    assert!(render_calls < resampled_output.len());
}

#[test]
fn session_output_converter_preserves_every_active_hardware_channel() {
    let mut converter = SessionOutputConverter::new(44_100, 48_000, MAX_OUTPUT_CHANNELS).unwrap();
    let mut outputs = [[0.0; MAX_OUTPUT_CHANNELS]; 4_096];
    let _ = converter.render_block(&mut outputs, |block| {
        for frame in block {
            for (channel, sample) in frame.iter_mut().enumerate() {
                *sample = (channel + 1) as f32 / MAX_OUTPUT_CHANNELS as f32;
            }
        }
        false
    });
    let output = outputs[outputs.len() - 1];
    for (channel, sample) in output.iter().enumerate() {
        let expected = (channel + 1) as f32 / MAX_OUTPUT_CHANNELS as f32;
        assert!((sample - expected).abs() < 0.01, "channel {channel}");
    }
}

#[test]
fn captures_multichannel_input_peaks_and_resets_the_snapshot() {
    let peaks = InputPeakBank::new();
    peaks.observe(&[0.25, -0.75, 1.25]);
    peaks.observe(&[-0.5, 0.5, 0.25]);
    let mut snapshot = [0.0; MAX_INPUT_CHANNELS];
    peaks.take_all(&mut snapshot);
    assert_eq!(&snapshot[..3], &[0.5, 0.75, 1.25]);
    peaks.take_all(&mut snapshot);
    assert_eq!(&snapshot[..3], &[0.0, 0.0, 0.0]);
}

#[test]
fn asio_resolves_one_shared_device_for_duplex_streams() {
    let mut calls = Vec::new();
    let (input, output) = resolve_stream_devices("asio", "us-1x2hr", "us-1x2hr", |id, input| {
        calls.push((id.to_owned(), input));
        Ok(id.to_owned())
    })
    .unwrap();

    assert_eq!(input, "us-1x2hr");
    assert_eq!(output, "us-1x2hr");
    assert_eq!(calls, [("us-1x2hr".to_owned(), true)]);
}

#[test]
fn non_asio_backends_resolve_independent_input_and_output_devices() {
    let mut calls = Vec::new();
    resolve_stream_devices("wasapi", "microphone", "speakers", |id, input| {
        calls.push((id.to_owned(), input));
        Ok(id.to_owned())
    })
    .unwrap();

    assert_eq!(
        calls,
        [
            ("microphone".to_owned(), true),
            ("speakers".to_owned(), false)
        ]
    );
}

#[test]
fn asio_rejects_different_input_and_output_drivers() {
    let result = resolve_stream_devices("asio", "input-driver", "output-driver", |_, _| {
        Ok(String::new())
    });

    assert!(result.is_err());
}

#[test]
fn decode_clip_audio_resamples_44100_to_48000() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "heron-decode-src-{}-{nonce}.bwf",
        std::process::id()
    ));
    write_deterministic_test_recording(
        RecordingStartConfig {
            path: path.to_string_lossy().into_owned(),
            asset_id: "decode-src-test".to_owned(),
            originator: "Heron test".to_owned(),
            origination_date: "2026-10-18".to_owned(),
            origination_time: "12:00:00".to_owned(),
            time_reference: 0,
            sample_rate: 44_100,
            channels: 2,
        },
        44_100,
        4_410,
    )
    .unwrap();

    let decoded = decode_clip_audio(&path.to_string_lossy(), 48_000).expect("resample decode");
    assert_eq!(decoded.len(), 4_800);
    assert!(decoded[0][0].abs() < 0.3);
    fs::remove_file(path).unwrap();
}

fn wait_for_stream_sample(stream: &mut StreamingClip, frame: usize) -> Option<StereoFrame> {
    for _ in 0..500 {
        if let Some(sample) = stream.poll_sample_at(frame) {
            return Some(sample);
        }
        thread::sleep(Duration::from_millis(2));
    }
    None
}

#[test]
fn streaming_src_matches_full_decode_across_windows() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "heron-stream-src-{}-{nonce}.bwf",
        std::process::id()
    ));
    // 5s @ 8k → 10s @ 16k (~3× 2s windows) without a huge fixture.
    let source_rate = 8_000;
    let target_rate = 16_000;
    let source_frames = source_rate * 5;
    write_deterministic_test_recording(
        RecordingStartConfig {
            path: path.to_string_lossy().into_owned(),
            asset_id: "stream-src-test".to_owned(),
            originator: "Heron test".to_owned(),
            origination_date: "2026-10-18".to_owned(),
            origination_time: "12:00:00".to_owned(),
            time_reference: 0,
            sample_rate: source_rate,
            channels: 2,
        },
        source_rate,
        source_frames,
    )
    .unwrap();

    let reference = decode_clip_audio(&path.to_string_lossy(), target_rate).expect("full decode");
    let (mut stream, frames) = spawn_streaming_clip(
        &crate::media::MediaFile::open(&path, None).unwrap(),
        target_rate,
        0,
    )
    .expect("spawn streaming src");
    assert_eq!(frames, reference.len());

    let window = (target_rate as usize) * 2;
    let mut streamed = Vec::with_capacity(frames);
    for frame in 0..frames {
        let sample = wait_for_stream_sample(&mut stream, frame)
            .unwrap_or_else(|| panic!("missing streamed frame {frame}"));
        streamed.push(sample);
    }

    let mut mean_err = 0.0_f64;
    for (a, b) in streamed.iter().zip(reference.iter()) {
        mean_err += f64::from((a[0] - b[0]).abs() + (a[1] - b[1]).abs()) * 0.5;
    }
    mean_err /= frames.max(1) as f64;
    assert!(
        mean_err < 0.04,
        "streaming vs full-decode mean abs error {mean_err}"
    );

    for boundary in [window, window * 2] {
        if boundary == 0 || boundary >= frames {
            continue;
        }
        let stream_step = (streamed[boundary][0] - streamed[boundary - 1][0]).abs();
        let ref_step = (reference[boundary][0] - reference[boundary - 1][0]).abs();
        assert!(
            (stream_step - ref_step).abs() < 0.05,
            "window boundary click at {boundary}: stream={stream_step} ref={ref_step}"
        );
    }

    drop(stream);
    fs::remove_file(path).unwrap();
}

#[test]
fn streaming_src_seek_matches_full_decode_segment() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "heron-stream-seek-{}-{nonce}.bwf",
        std::process::id()
    ));
    let source_rate = 8_000;
    let target_rate = 16_000;
    let source_frames = source_rate * 3;
    write_deterministic_test_recording(
        RecordingStartConfig {
            path: path.to_string_lossy().into_owned(),
            asset_id: "stream-seek-test".to_owned(),
            originator: "Heron test".to_owned(),
            origination_date: "2026-10-18".to_owned(),
            origination_time: "12:00:00".to_owned(),
            time_reference: 0,
            sample_rate: source_rate,
            channels: 2,
        },
        source_rate,
        source_frames,
    )
    .unwrap();

    let reference = decode_clip_audio(&path.to_string_lossy(), target_rate).expect("full decode");
    let seek_at = reference.len() / 3;
    let (mut stream, frames) = spawn_streaming_clip(
        &crate::media::MediaFile::open(&path, None).unwrap(),
        target_rate,
        seek_at,
    )
    .expect("spawn streaming seek");
    assert_eq!(frames, reference.len());

    let mut mean_err = 0.0_f64;
    let compare = 1_024.min(reference.len().saturating_sub(seek_at));
    // Source pre-roll should leave the first audible frames settled.
    let end = (seek_at + compare).min(reference.len());
    for (offset, expected) in reference[seek_at..end].iter().enumerate() {
        let frame = seek_at + offset;
        let sample = wait_for_stream_sample(&mut stream, frame)
            .unwrap_or_else(|| panic!("missing seek frame {frame}"));
        mean_err += f64::from((sample[0] - expected[0]).abs());
    }
    mean_err /= compare.max(1) as f64;
    assert!(mean_err < 0.08, "seek segment mean abs error {mean_err}");

    drop(stream);
    fs::remove_file(path).unwrap();
}

#[test]
fn streaming_clip_prefetches_and_restarts_after_a_seek_generation() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "heron-streaming-{}-{nonce}.bwf",
        std::process::id()
    ));
    write_deterministic_test_recording(
        RecordingStartConfig {
            path: path.to_string_lossy().into_owned(),
            asset_id: "streaming-test".to_owned(),
            originator: "Heron test".to_owned(),
            origination_date: "2026-07-24".to_owned(),
            origination_time: "12:00:00".to_owned(),
            time_reference: 0,
            sample_rate: 48_000,
            channels: 2,
        },
        48_000,
        144_000,
    )
    .unwrap();
    let (mut stream, frames) = spawn_streaming_clip(
        &crate::media::MediaFile::open(&path, None).unwrap(),
        48_000,
        0,
    )
    .unwrap();
    assert_eq!(frames, 144_000);
    assert!(stream.sample_at(0).is_some());

    // At the refill watermark playback still needs the last half second from
    // the active window. Once the worker swaps, the next frame must be ready.
    let cursor = 72_000;
    let previous = stream.control.active_window.load(Ordering::Acquire);
    assert!(stream.poll_sample_at(cursor).is_some());
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while stream.control.active_window.load(Ordering::Acquire) == previous {
        assert!(
            std::time::Instant::now() < deadline,
            "prefetch never published"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(stream.sample_at(cursor + 1).is_some());

    let mut refilled = false;
    for frame in 1_234..1_334 {
        if stream.sample_at(frame).is_some() {
            refilled = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(refilled);
    drop(stream);
    fs::remove_file(path).unwrap();
}

#[test]
fn frames_to_nanos_scales_with_sample_rate() {
    assert_eq!(frames_to_nanos(48_000, 48_000), 1_000_000_000);
    assert_eq!(frames_to_nanos(24_000, 48_000), 500_000_000);
    assert_eq!(frames_to_nanos(0, 48_000), 0);
}

#[test]
fn build_mixer_runtime_rejects_zero_sample_rate() {
    let mut graph = simple_native_graph();
    graph.sample_rate = 0;
    assert_build_err(
        build_mixer_runtime(
            graph,
            1,
            test_transport(48_000),
            Arc::new(InputPeakBank::new()),
            &HashMap::new(),
        ),
        "sample rate must be positive",
    );
}

#[test]
fn build_mixer_runtime_rejects_invalid_armed_input_mapping() {
    let mut graph = simple_native_graph();
    graph.channels[0].record_armed = true;
    graph.channels[0].input_monitoring = false;
    graph.channels[0].input_source = Some("hardware".into());
    graph.channels[0].input_channels = vec![];
    assert_build_err(
        build_mixer_runtime(
            graph,
            1,
            test_transport(48_000),
            Arc::new(InputPeakBank::new()),
            &HashMap::new(),
        ),
        "armed track has an invalid input mapping",
    );
}

#[test]
fn build_mixer_runtime_rejects_invalid_monitor_input_mapping() {
    let mut graph = simple_native_graph();
    graph.channels[0].input_monitoring = true;
    graph.channels[0].input_source = Some("hardware".into());
    graph.channels[0].input_channels = vec![1, 2, 3];
    assert_build_err(
        build_mixer_runtime(
            graph,
            1,
            test_transport(48_000),
            Arc::new(InputPeakBank::new()),
            &HashMap::new(),
        ),
        "monitored track has an invalid input mapping",
    );
}

#[test]
fn render_block_rejects_mismatched_buffers_and_silence_when_stopped() {
    let mut runtime = transport_test_runtime(48_000, 1_000, 0, TRANSPORT_STOPPED);
    let inputs = vec![[0.5; MAX_INPUT_CHANNELS]; 8];
    let mut outputs = vec![[0.25; MAX_OUTPUT_CHANNELS]; 4];
    assert!(runtime.render_block(&inputs, &mut outputs, None, None));
    assert!(
        outputs
            .iter()
            .all(|frame| frame.iter().all(|sample| *sample == 0.0))
    );

    let inputs = vec![[0.5; MAX_INPUT_CHANNELS]; 16];
    let mut outputs = vec![[0.25; MAX_OUTPUT_CHANNELS]; 16];
    assert!(!runtime.render_block(&inputs, &mut outputs, None, None));
    assert!(
        outputs
            .iter()
            .all(|frame| frame.iter().all(|sample| *sample == 0.0))
    );
}
