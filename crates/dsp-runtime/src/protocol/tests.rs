use super::plugin_failure_fixture::{PluginFailureFixture, PluginFailureFixtureContext};
use super::*;

#[test]
fn every_returning_plugin_stage_has_a_deterministic_failure_fixture() {
    let context = PluginFailureFixtureContext {
        instance_id: "fixture-plugin".to_owned(),
        instance_generation: 7,
        graph_revision: 11,
    };
    let stages = [
        PluginFailureStage::Initialize,
        PluginFailureStage::Restore,
        PluginFailureStage::Process,
        PluginFailureStage::Parameter,
        PluginFailureStage::Editor,
        PluginFailureStage::StateSave,
        PluginFailureStage::Ara,
    ];

    for stage in stages {
        let failure = PluginFailureFixture::returning(stage)
            .reject::<()>(&context)
            .expect_err("a returning fixture must reject deterministically");
        assert_eq!(failure.instance_generation, 7);
        assert_eq!(failure.graph_revision, 11);
        assert_eq!(failure.stage, stage);
        assert_eq!(failure.outcome, PluginFailureOutcome::Failed);
        assert!(failure.recoverable);
    }
}

#[test]
fn every_plugin_failure_category_maps_to_one_typed_terminal_outcome() {
    let context = PluginFailureFixtureContext {
        instance_id: "fixture-plugin".to_owned(),
        instance_generation: 7,
        graph_revision: 11,
    };
    let expected = [
        (
            PluginFailureCategory::PluginRejected,
            PluginFailureOutcome::Failed,
        ),
        (
            PluginFailureCategory::InvalidOutput,
            PluginFailureOutcome::Failed,
        ),
        (
            PluginFailureCategory::HostPanic,
            PluginFailureOutcome::Quarantined,
        ),
        (
            PluginFailureCategory::QueueOverflow,
            PluginFailureOutcome::Failed,
        ),
        (
            PluginFailureCategory::StaleGeneration,
            PluginFailureOutcome::Failed,
        ),
        (
            PluginFailureCategory::HostState,
            PluginFailureOutcome::Quarantined,
        ),
    ];

    for (category, outcome) in expected {
        let failure = PluginFailureFixture::category(category)
            .reject::<()>(&context)
            .expect_err("a category fixture must reject deterministically");
        assert_eq!(failure.category, category);
        assert_eq!(failure.outcome, outcome);
        assert_eq!(failure.recoverable, outcome == PluginFailureOutcome::Failed);
    }
}

#[test]
fn host_panic_fixture_catches_only_an_unwind_safe_non_realtime_callback() {
    let context = PluginFailureFixtureContext {
        instance_id: "fixture-plugin".to_owned(),
        instance_generation: 7,
        graph_revision: 11,
    };
    let success =
        PluginFailureFixture::catch_host_panic(PluginFailureStage::Editor, &context, || 42);
    assert_eq!(success, Ok(42));

    let failure =
        PluginFailureFixture::catch_host_panic(PluginFailureStage::Editor, &context, || {
            panic!("deterministic host-owned fixture panic")
        })
        .expect_err("the fixture panic must become a typed failure");
    assert_eq!(failure.category, PluginFailureCategory::HostPanic);
    assert_eq!(failure.stage, PluginFailureStage::Editor);
    assert_eq!(failure.outcome, PluginFailureOutcome::Quarantined);
    assert!(!failure.recoverable);
}

#[test]
fn malformed_plugin_failures_are_rejected_by_rust_deserialization() {
    let valid = serde_json::json!({
        "instance_id": "fixture-plugin",
        "instance_generation": 7,
        "graph_revision": 11,
        "category": "plugin-rejected",
        "stage": "initialize",
        "outcome": "failed",
        "recoverable": true,
        "diagnostic_id": "fixture:initialize",
        "message": "fixture rejection"
    });
    let mut missing_generation = valid.clone();
    missing_generation
        .as_object_mut()
        .expect("fixture JSON is an object")
        .remove("instance_generation");
    assert!(serde_json::from_value::<PluginRuntimeFailure>(missing_generation).is_err());

    let mut unknown_stage = valid.clone();
    unknown_stage["stage"] = serde_json::json!("native-crash");
    assert!(serde_json::from_value::<PluginRuntimeFailure>(unknown_stage).is_err());

    let mut extra_field = valid;
    extra_field["ambient_current_plugin"] = serde_json::json!(true);
    assert!(serde_json::from_value::<PluginRuntimeFailure>(extra_field).is_err());
}

#[test]
fn plugin_editor_commands_use_the_documented_wire_context() {
    let context = PluginEditorContext {
        channel_name: "主唱".to_owned(),
        channel_color: "#58c6c2".to_owned(),
        plugin_name: "Heron Gain".to_owned(),
        appearance: PluginEditorAppearance {
            theme: PluginEditorTheme::Light,
            locale: PluginEditorLocale::ZhCmnHansCn,
        },
    };
    for command in [
        ControlCommand::OpenPluginEditor {
            instance_id: "gain-1".to_owned(),
            preference: PluginEditorPreference {
                mode: PluginEditorMode::Parameters,
                zoom_percent: 200,
            },
            context: context.clone(),
        },
        ControlCommand::ConfigurePluginEditorAppearance {
            appearance: context.appearance,
        },
    ] {
        let bytes = rmp_serde::to_vec_named(&command).unwrap();
        let wire: serde_json::Value = rmp_serde::from_slice(&bytes).unwrap();
        let appearance = serde_json::json!({"theme": "light", "locale": "zh-cmn-Hans-CN"});
        match &command {
            ControlCommand::OpenPluginEditor { .. } => {
                assert_eq!(wire["type"], "open-plugin-editor");
                assert_eq!(wire["instance_id"], "gain-1");
                assert_eq!(
                    wire["preference"],
                    serde_json::json!({"mode": "parameters", "zoom_percent": 200})
                );
                assert_eq!(
                    wire["context"],
                    serde_json::json!({
                        "channel_name": "主唱", "channel_color": "#58c6c2",
                        "plugin_name": "Heron Gain", "appearance": appearance
                    })
                );
            }
            ControlCommand::ConfigurePluginEditorAppearance { .. } => {
                assert_eq!(wire["type"], "configure-plugin-editor-appearance");
                assert_eq!(wire["appearance"], appearance);
            }
            _ => unreachable!(),
        }
        assert_eq!(
            rmp_serde::from_slice::<ControlCommand>(&bytes).unwrap(),
            command
        );
    }
}

#[test]
fn graph_transaction_wire_keeps_lossless_epochs_and_resource_authority() {
    let engine = ResourceRef {
        kind: ResourceKind::AudioEngine,
        id: "engine".to_owned(),
        epoch: u64::MAX.to_string(),
        generation: 2,
    };
    let project_graph = ResourceRef {
        kind: ResourceKind::ProjectGraph,
        id: "graph".to_owned(),
        epoch: "main-epoch".to_owned(),
        generation: 4,
    };
    let command = ControlCommand::PrepareGraph {
        meta: RpcRequestMeta {
            protocol_version: GRAPH_PROTOCOL_VERSION,
            request_id: "request-1".to_owned(),
            target: Some(engine),
            expected_revision: Some(7),
            mutation: Some(RpcMutationMeta {
                operation_id: "operation-1".to_owned(),
                idempotency_key: "graph:8".to_owned(),
            }),
        },
        request: Box::new(PrepareGraphRequest {
            helper_epoch: u64::MAX.to_string(),
            project_graph,
            base_revision: 7,
            graph_revision: 8,
            graph: empty_graph(),
        }),
    };

    let bytes = rmp_serde::to_vec_named(&command).expect("graph transaction must encode");
    let wire: serde_json::Value = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(wire["type"], "prepare-graph");
    assert_eq!(
        wire["meta"]["target"],
        serde_json::json!({
            "kind": "audio-engine", "id": "engine", "epoch": "18446744073709551615", "generation": 2
        })
    );
    assert_eq!(wire["meta"]["expectedRevision"], 7);
    assert_eq!(
        wire["meta"]["mutation"],
        serde_json::json!({
            "operationId": "operation-1", "idempotencyKey": "graph:8"
        })
    );
    assert_eq!(wire["request"]["helperEpoch"], "18446744073709551615");
    assert_eq!(
        wire["request"]["projectGraph"],
        serde_json::json!({
            "kind": "project-graph", "id": "graph", "epoch": "main-epoch", "generation": 4
        })
    );
    assert_eq!(wire["request"]["baseRevision"], 7);
    assert_eq!(wire["request"]["graphRevision"], 8);
    assert_eq!(
        rmp_serde::from_slice::<ControlCommand>(&bytes).expect("graph transaction must decode"),
        command
    );
}

#[test]
fn full_graph_requests_preserve_runtime_defaults() {
    let mut wire = serde_json::to_value(empty_graph()).unwrap();
    wire.as_object_mut().unwrap().remove("project_end_tick");
    wire.as_object_mut().unwrap().remove("latency_policy");
    wire["plugins"] = serde_json::json!([{
        "instance_id": "effect", "channel_id": "channel", "role": "insert",
        "slot_order": 0, "enabled": true, "latency_samples": 0, "tail_samples": 0
    }]);
    let graph: LiveMixerGraph = serde_json::from_value(wire).unwrap();
    assert_eq!(graph.project_end_tick, 61_440);
    assert_eq!(graph.latency_policy, LiveLatencyPolicy::Normal);
    assert_eq!(graph.plugins[0].instance_generation, 1);
    assert_eq!(graph.plugins[0].audio_mode, PluginAudioMode::Stereo);
    assert!(graph.plugins[0].aux_input_buses.is_empty());
    assert!(!graph.plugins[0].duplicate_mono_output);
}

#[test]
fn committed_graph_restoration_uses_the_existing_revision_and_resource_boundary() {
    let wire = serde_json::json!({
        "type": "restore-committed-graph",
        "meta": {
            "protocolVersion": GRAPH_PROTOCOL_VERSION,
            "requestId": "restore-request",
            "target": { "kind": "audio-engine", "id": "engine", "epoch": "42", "generation": 1 },
            "expectedRevision": 7,
            "mutation": { "operationId": "restore-operation", "idempotencyKey": "restore-operation" }
        },
        "request": {
            "helperEpoch": "42",
            "projectGraph": { "kind": "project-graph", "id": "graph", "epoch": "project", "generation": 1 },
            "baseRevision": 7
        }
    });
    let command: ControlCommand = serde_json::from_value(wire.clone())
        .expect("the host must accept restoration without a replacement graph or new revision");
    let bytes = rmp_serde::to_vec_named(&command).expect("restoration must encode");
    let encoded: serde_json::Value = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(encoded, wire);
}

#[test]
fn audio_wire_distinguishes_session_input_and_output_sample_rates() {
    let command = ControlCommand::StartAudioEngine {
        config: AudioEngineConfig {
            backend: "mock".to_owned(),
            input_device_id: "input".to_owned(),
            output_device_id: "output".to_owned(),
            buffer_size: 128,
            session_sample_rate: Some(44_100),
        },
    };
    let command_bytes = rmp_serde::to_vec_named(&command).unwrap();
    let wire: serde_json::Value = rmp_serde::from_slice(&command_bytes).unwrap();
    assert_eq!(wire["type"], "start-audio-engine");
    assert_eq!(wire["config"]["session_sample_rate"], 44_100);
    assert_eq!(
        rmp_serde::from_slice::<ControlCommand>(&command_bytes).unwrap(),
        command
    );

    let runtime = AudioRuntime {
        state: "running".to_owned(),
        requested_buffer_size: Some(128),
        sample_rate: Some(44_100),
        input_sample_rate: Some(48_000),
        output_sample_rate: Some(48_000),
        input_buffer_size: Some(128),
        output_buffer_size: Some(128),
        ring_buffer_capacity_frames: Some(512),
        ring_buffer_fill_frames: Some(256),
        input_latency_ms: Some(1.0),
        output_latency_ms: Some(1.0),
        ring_buffer_latency_ms: Some(1.0),
        engine_latency_ms: Some(2.0),
        estimated_round_trip_latency_ms: Some(5.0),
        xruns: 0,
        clock_sync: "shared".to_owned(),
        buffer_fallback: false,
    };
    let runtime_bytes = rmp_serde::to_vec_named(&runtime).unwrap();
    let wire: serde_json::Value = rmp_serde::from_slice(&runtime_bytes).unwrap();
    assert_eq!(wire["sample_rate"], 44_100);
    assert_eq!(wire["input_sample_rate"], 48_000);
    assert_eq!(wire["output_sample_rate"], 48_000);
    assert_eq!(
        rmp_serde::from_slice::<AudioRuntime>(&runtime_bytes).unwrap(),
        runtime
    );
}

#[test]
fn mixer_send_taps_use_stable_kebab_case_wire_values() {
    for (tap, wire_value) in [
        (LiveMixerSendTap::Pre, "pre"),
        (LiveMixerSendTap::Post, "post"),
        (LiveMixerSendTap::PostPan, "post-pan"),
    ] {
        let bytes = rmp_serde::to_vec(&tap).unwrap();
        assert_eq!(rmp_serde::from_slice::<String>(&bytes).unwrap(), wire_value);
        assert_eq!(
            rmp_serde::from_slice::<LiveMixerSendTap>(&bytes).unwrap(),
            tap
        );
    }

    let unknown = rmp_serde::to_vec(&"unknown").unwrap();
    assert!(rmp_serde::from_slice::<LiveMixerSendTap>(&unknown).is_err());
}

fn empty_graph() -> LiveMixerGraph {
    LiveMixerGraph {
        sample_rate: 48_000,
        project_end_tick: 61_440,
        latency_policy: LiveLatencyPolicy::Normal,
        channels: vec![],
        sends: vec![],
        clips: vec![],
        plugins: vec![],
        midi_clips: vec![],
        tempo_events: vec![TempoEvent {
            tick: 0,
            beats_per_minute: 120.0,
        }],
        time_signature_events: vec![TimeSignatureEvent {
            tick: 0,
            numerator: 4,
            denominator: 4,
        }],
    }
}
