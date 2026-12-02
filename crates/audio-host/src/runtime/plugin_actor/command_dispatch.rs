use super::graph_deployment::{log_graph_transaction_failure, update_graph_midi_routes};
use super::loading::resolve_deferred_binary;
use super::{
    ActorCommand, ActorRequest, BinaryPayload, ControlCommand, ControlResult,
    GraphTransactionRequest, GraphTransactionState, GraphTransactionValue, LiveMixerGraph,
    PreparedGraphCandidate, UiMailboxWaker, Vst3ActorDeps, engine, forward_to_ui, graph_busy_error,
    graph_conflict_error, graph_dependency_error, graph_failure, graph_stale_error, graph_success,
    graph_timeout_error, graph_validation_error, mpsc, oneshot, publish_built_graph,
    refresh_graph_handles, std_mpsc, validate_graph_meta, validate_graph_request,
    wait_for_graph_publication,
};

pub(in crate::runtime) async fn audio_plugin_actor(
    mut inbox: mpsc::Receiver<ActorRequest>,
    deps: Vst3ActorDeps,
) {
    let Vst3ActorDeps {
        ui_proxy,
        ui_sender,
        processors,
        handles,
        engine_sender,
        audio_engine,
        graph_build_gate,
        session_epoch,
        bounce_jobs,
        freeze_jobs,
        plugin_analysis_jobs,
    } = deps;
    let mut graph_snapshot: Option<LiveMixerGraph> = None;
    let mut graph_transactions = GraphTransactionState::new(session_epoch);
    while let Some(message) = inbox.recv().await {
        let offline_graph = match &message.command {
            ActorCommand::Control(ControlCommand::StartBounceOutput { request }) => {
                Some(&request.graph)
            }
            ActorCommand::Control(ControlCommand::StartTrackFreeze { request }) => {
                Some(&request.graph)
            }
            _ => None,
        };
        if let Some(graph) = offline_graph.filter(|g| !g.plugins.is_empty())
            && let error @ ControlResult::Error { .. } = dispatch_ui_actor_command(
                &ui_sender,
                &ui_proxy,
                ActorCommand::SyncOfflineAraGraph {
                    graph: graph.clone(),
                },
            )
            .await
        {
            let _ = message.reply.send(error);
            continue;
        }
        let cut = matches!(
            &message.command,
            ActorCommand::Control(ControlCommand::ActivateGraphCut { .. })
        );
        let result = match message.command {
            ActorCommand::BuildGraph { .. }
            | ActorCommand::PublishBuiltGraph { .. }
            | ActorCommand::PreparePluginGraph { .. }
            | ActorCommand::ActivatePluginGraph { .. }
            | ActorCommand::FinishPluginGraph { .. }
            | ActorCommand::RollbackPluginGraph { .. }
            | ActorCommand::AbortPluginGraph { .. } => {
                control_error! {
                    message: "VST3 actor does not accept internal graph lifecycle commands".into(),
                }
            }
            command @ (ActorCommand::SyncAraGraph { .. }
            | ActorCommand::SyncOfflineAraGraph { .. }) => {
                forward_to_ui(
                    &ui_sender,
                    &ui_proxy,
                    ActorRequest {
                        command,
                        reply: message.reply,
                    },
                )
                .await;
                continue;
            }
            ActorCommand::Parameter(command) => {
                forward_to_ui(
                    &ui_sender,
                    &ui_proxy,
                    ActorRequest {
                        command: ActorCommand::Parameter(command),
                        reply: message.reply,
                    },
                )
                .await;
                continue;
            }
            ActorCommand::Control(command) => match command {
                command @ (ControlCommand::StartPluginAnalysis { .. }
                | ControlCommand::PluginAnalysisStatus { .. }
                | ControlCommand::CancelPluginAnalysis { .. }
                | ControlCommand::ReleasePluginAnalysis { .. }) => {
                    super::plugin_analysis_dispatch::dispatch(
                        command,
                        &processors,
                        &plugin_analysis_jobs,
                    )
                }
                ControlCommand::Ping => {
                    forward_to_ui(
                        &ui_sender,
                        &ui_proxy,
                        ActorRequest {
                            command: ActorCommand::Control(ControlCommand::Ping),
                            reply: message.reply,
                        },
                    )
                    .await;
                    continue;
                }
                ControlCommand::LoadPlugin {
                    instance_id,
                    locator,
                    plugin_kind,
                    audio_mode,
                    active_aux_inputs,
                    sample_rate,
                    state,
                    ara_factory_class_id,
                } => {
                    let chunks = state
                        .chunks
                        .into_iter()
                        .map(|chunk| {
                            resolve_deferred_binary(chunk.bytes).map(|bytes| {
                                heron_dsp_runtime::protocol::PluginStateChunk {
                                    key: chunk.key,
                                    bytes: BinaryPayload::inline(bytes.as_slice().to_vec()),
                                }
                            })
                        })
                        .collect::<Result<Vec<_>, _>>();
                    match chunks {
                        Ok(chunks) => {
                            forward_to_ui(
                                &ui_sender,
                                &ui_proxy,
                                ActorRequest {
                                    command: ActorCommand::Control(ControlCommand::LoadPlugin {
                                        instance_id,
                                        locator,
                                        plugin_kind,
                                        audio_mode,
                                        active_aux_inputs,
                                        sample_rate,
                                        state: heron_dsp_runtime::protocol::PluginStateEnvelope {
                                            version: state.version,
                                            chunks,
                                        },
                                        ara_factory_class_id,
                                    }),
                                    reply: message.reply,
                                },
                            )
                            .await;
                            continue;
                        }
                        Err(message) => {
                            control_error! { message }
                        }
                    }
                }
                command @ (ControlCommand::UnloadPlugin { .. }
                | ControlCommand::PluginParameters { .. }
                | ControlCommand::SetPluginParameter { .. }
                | ControlCommand::SavePluginState { .. }
                | ControlCommand::RetryPlugin { .. }
                | ControlCommand::OpenPluginEditor { .. }
                | ControlCommand::ConfigurePluginEditorAppearance { .. }
                | ControlCommand::ApplyPluginEditorAction { .. }
                | ControlCommand::ResolvePluginSidechainRoute { .. }
                | ControlCommand::ClosePluginEditor { .. }) => {
                    forward_to_ui(
                        &ui_sender,
                        &ui_proxy,
                        ActorRequest {
                            command: ActorCommand::Control(command),
                            reply: message.reply,
                        },
                    )
                    .await;
                    continue;
                }
                ControlCommand::StartBounceOutput { request } => {
                    let native = (|| {
                        let slots = processors
                            .lock()
                            .map_err(|_| "VST3 processor registry is poisoned".to_owned())?
                            .clone();
                        audio_engine.set_plugin_processors(slots.clone());
                        Ok(slots)
                    })();
                    match native.and_then(|slots| bounce_jobs.start(*request, slots)) {
                        Ok(status) => ControlResult::BounceOutput { status },
                        Err(message) => control_error! { message },
                    }
                }
                ControlCommand::BounceOutputStatus { operation_id } => {
                    match bounce_jobs.status(&operation_id) {
                        Ok(status) => ControlResult::BounceOutput { status },
                        Err(message) => control_error! { message },
                    }
                }
                ControlCommand::StartTrackFreeze { request } => {
                    let native = (|| {
                        let slots = processors
                            .lock()
                            .map_err(|_| "plug-in processor registry is poisoned".to_owned())?
                            .clone();
                        audio_engine.set_plugin_processors(slots.clone());
                        Ok(slots)
                    })();
                    match native.and_then(|slots| freeze_jobs.start(*request, slots)) {
                        Ok(status) => ControlResult::TrackFreeze { status },
                        Err(message) => control_error! { message },
                    }
                }
                ControlCommand::TrackFreezeStatus { operation_id } => {
                    match freeze_jobs.status(&operation_id) {
                        Ok(status) => ControlResult::TrackFreeze { status },
                        Err(message) => control_error! { message },
                    }
                }
                ControlCommand::CancelTrackFreeze { operation_id } => {
                    match freeze_jobs.cancel(&operation_id) {
                        Ok(status) => ControlResult::TrackFreeze { status },
                        Err(message) => control_error! { message },
                    }
                }
                ControlCommand::CancelBounceOutput { operation_id } => {
                    match bounce_jobs.cancel(&operation_id) {
                        Ok(status) => ControlResult::BounceOutput { status },
                        Err(message) => control_error! { message },
                    }
                }
                ControlCommand::PrepareGraph { meta, request } => {
                    let transaction_request = GraphTransactionRequest {
                        helper_epoch: request.helper_epoch.clone(),
                        project_graph: request.project_graph.clone(),
                        base_revision: request.base_revision,
                    };
                    let validated = match validate_graph_request(
                        &meta,
                        &transaction_request,
                        &graph_transactions.helper_epoch,
                        graph_transactions.committed_revision,
                    ) {
                        Ok(validated) => validated,
                        Err(error) => {
                            let _ = message.reply.send(graph_failure(&meta, error));
                            continue;
                        }
                    };
                    let Some(operation_id) = validated.operation_id else {
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_validation_error(&meta, "mutation"),
                        ));
                        continue;
                    };
                    graph_transactions.observe_engine(validated.engine);
                    if request.graph_revision <= request.base_revision {
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_validation_error(&meta, "graphRevision"),
                        ));
                        continue;
                    }
                    if let Some(candidate) = graph_transactions.candidate.as_ref() {
                        let result = if candidate.operation_id == operation_id
                            && candidate.project_graph == request.project_graph
                            && candidate.base_revision == request.base_revision
                            && candidate.graph_revision == request.graph_revision
                        {
                            graph_success(
                                &meta,
                                candidate.graph_revision,
                                GraphTransactionValue::Prepared {
                                    snapshot: graph_transactions
                                        .snapshot_with_engine(&audio_engine),
                                },
                            )
                        } else {
                            graph_failure(
                                &meta,
                                graph_busy_error(&meta, Some(candidate.operation_id.clone())),
                            )
                        };
                        let _ = message.reply.send(result);
                        continue;
                    }

                    let build_guard = std::sync::Arc::clone(&graph_build_gate).lock_owned().await;
                    let candidate_processors = std::sync::Arc::new(std::sync::Mutex::new(
                        std::collections::HashMap::new(),
                    ));
                    let plugin_prepare = dispatch_ui_actor_command(
                        &ui_sender,
                        &ui_proxy,
                        ActorCommand::PreparePluginGraph {
                            operation_id: operation_id.clone(),
                            graph: request.graph.clone(),
                            processors: std::sync::Arc::clone(&candidate_processors),
                        },
                    )
                    .await;
                    if let ControlResult::Error { error } = plugin_prepare {
                        log_graph_transaction_failure(
                            &meta,
                            "plugin-prepare",
                            &error.correlation_id,
                        );
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_dependency_error(&meta, request.project_graph),
                        ));
                        continue;
                    }

                    let graph = request.graph;
                    // The engine resolves the wire graph inside `begin_graph_build`,
                    // so the endpoints this graph refers to must be registered
                    // first. A failed build retires them with the candidate.
                    let input = match candidate_processors
                        .lock()
                        .map(|processors| processors.clone())
                        .map_err(|_| "VST3 processor registry is poisoned".to_owned())
                    {
                        Ok(processors) => {
                            audio_engine.set_plugin_processors(processors);
                            audio_engine.begin_graph_build(&graph, request.graph_revision)
                        }
                        Err(error) => {
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::AbortPluginGraph {
                                    operation_id: operation_id.clone(),
                                },
                            )
                            .await;
                            log_graph_transaction_failure(&meta, "materialize", &error);
                            let _ = message.reply.send(graph_failure(
                                &meta,
                                graph_dependency_error(&meta, request.project_graph),
                            ));
                            continue;
                        }
                    };
                    let input = match input {
                        Ok(input) => input,
                        Err(error) => {
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::AbortPluginGraph {
                                    operation_id: operation_id.clone(),
                                },
                            )
                            .await;
                            log_graph_transaction_failure(&meta, "begin", &error);
                            let _ = message.reply.send(graph_failure(
                                &meta,
                                graph_dependency_error(&meta, request.project_graph),
                            ));
                            continue;
                        }
                    };
                    let built = match crate::graph_compilation::compile(input).await {
                        Ok(built) => built,
                        Err(error) => {
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::AbortPluginGraph {
                                    operation_id: operation_id.clone(),
                                },
                            )
                            .await;
                            log_graph_transaction_failure(&meta, "compile", &error);
                            let _ = message.reply.send(graph_failure(
                                &meta,
                                graph_dependency_error(&meta, request.project_graph),
                            ));
                            continue;
                        }
                    };
                    graph_transactions.prepare(PreparedGraphCandidate {
                        operation_id,
                        project_graph: request.project_graph,
                        base_revision: request.base_revision,
                        graph_revision: request.graph_revision,
                        graph,
                        built,
                        build_guard,
                    });
                    graph_success(
                        &meta,
                        request.graph_revision,
                        GraphTransactionValue::Prepared {
                            snapshot: graph_transactions.snapshot_with_engine(&audio_engine),
                        },
                    )
                }
                ControlCommand::ActivateGraph { meta, request }
                | ControlCommand::ActivateGraphCut { meta, request } => {
                    let validated = match validate_graph_request(
                        &meta,
                        &request,
                        &graph_transactions.helper_epoch,
                        graph_transactions.committed_revision,
                    ) {
                        Ok(validated) => validated,
                        Err(error) => {
                            let _ = message.reply.send(graph_failure(&meta, error));
                            continue;
                        }
                    };
                    let Some(operation_id) = validated.operation_id else {
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_validation_error(&meta, "mutation"),
                        ));
                        continue;
                    };
                    graph_transactions.observe_engine(validated.engine);
                    if let Some(candidate) = graph_transactions.candidate.as_ref()
                        && candidate.operation_id != operation_id
                    {
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_busy_error(&meta, Some(candidate.operation_id.clone())),
                        ));
                        continue;
                    }
                    let Some(candidate) = graph_transactions.take_candidate(&operation_id) else {
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_stale_error(
                                &meta,
                                request.project_graph,
                                heron_dsp_runtime::protocol::RpcStaleReason::Missing,
                            ),
                        ));
                        continue;
                    };
                    if candidate.project_graph != request.project_graph
                        || candidate.base_revision != request.base_revision
                    {
                        graph_transactions.restore_candidate(candidate);
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_validation_error(&meta, "projectGraph"),
                        ));
                        continue;
                    }

                    let plugin_activate = dispatch_ui_actor_command(
                        &ui_sender,
                        &ui_proxy,
                        ActorCommand::ActivatePluginGraph {
                            operation_id: operation_id.clone(),
                        },
                    )
                    .await;
                    if let ControlResult::Error { error } = plugin_activate {
                        log_graph_transaction_failure(
                            &meta,
                            "plugin-activate",
                            &error.correlation_id,
                        );
                        graph_transactions.restore_candidate(candidate);
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_dependency_error(&meta, request.project_graph),
                        ));
                        continue;
                    }

                    let previous_graph = graph_snapshot.clone();
                    let ara_result = dispatch_ui_actor_command(
                        &ui_sender,
                        &ui_proxy,
                        ActorCommand::SyncAraGraph {
                            graph: Some(candidate.graph.clone()),
                        },
                    )
                    .await;
                    if let ControlResult::Error { error } = ara_result {
                        log_graph_transaction_failure(&meta, "ara", &error.correlation_id);
                        let _ = dispatch_ui_actor_command(
                            &ui_sender,
                            &ui_proxy,
                            ActorCommand::SyncAraGraph {
                                graph: previous_graph,
                            },
                        )
                        .await;
                        let _ = dispatch_ui_actor_command(
                            &ui_sender,
                            &ui_proxy,
                            ActorCommand::RollbackPluginGraph {
                                operation_id: operation_id.clone(),
                            },
                        )
                        .await;
                        let dependency = candidate.project_graph.clone();
                        graph_transactions
                            .finish_not_committed(candidate.operation_id, candidate.graph_revision);
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_dependency_error(&meta, dependency),
                        ));
                        continue;
                    }

                    let PreparedGraphCandidate {
                        operation_id,
                        project_graph,
                        graph_revision: candidate_revision,
                        graph,
                        mut built,
                        build_guard: _build_guard,
                        ..
                    } = candidate;
                    if cut {
                        built.enable_live_cut();
                    }
                    match publish_built_graph(&engine_sender, built).await {
                        ControlResult::Accepted => {
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::FinishPluginGraph {
                                    operation_id: operation_id.clone(),
                                },
                            )
                            .await;
                            update_graph_midi_routes(&graph);
                            refresh_graph_handles(&handles, &graph);
                            graph_snapshot = Some(graph);
                            graph_transactions.commit(
                                operation_id,
                                project_graph,
                                candidate_revision,
                            );
                            if wait_for_graph_publication(&audio_engine, candidate_revision).await {
                                graph_success(
                                    &meta,
                                    candidate_revision,
                                    GraphTransactionValue::Activated {
                                        snapshot: graph_transactions
                                            .snapshot_with_engine(&audio_engine),
                                    },
                                )
                            } else {
                                graph_failure(&meta, graph_timeout_error(&meta))
                            }
                        }
                        ControlResult::Error { error } => {
                            log_graph_transaction_failure(&meta, "publish", &error.correlation_id);
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::SyncAraGraph {
                                    graph: previous_graph,
                                },
                            )
                            .await;
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::RollbackPluginGraph {
                                    operation_id: operation_id.clone(),
                                },
                            )
                            .await;
                            graph_transactions
                                .finish_not_committed(operation_id, candidate_revision);
                            if audio_engine.published_graph_generation() >= candidate_revision {
                                graph_failure(
                                    &meta,
                                    graph_conflict_error(
                                        &meta,
                                        candidate_revision,
                                        audio_engine.published_graph_generation(),
                                    ),
                                )
                            } else {
                                graph_failure(
                                    &meta,
                                    graph_dependency_error(&meta, request.project_graph),
                                )
                            }
                        }
                        other => {
                            let _ = other;
                            log_graph_transaction_failure(
                                &meta,
                                "publish-result",
                                &"unexpected engine actor result",
                            );
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::SyncAraGraph {
                                    graph: previous_graph,
                                },
                            )
                            .await;
                            let _ = dispatch_ui_actor_command(
                                &ui_sender,
                                &ui_proxy,
                                ActorCommand::RollbackPluginGraph {
                                    operation_id: operation_id.clone(),
                                },
                            )
                            .await;
                            graph_transactions
                                .finish_not_committed(operation_id, candidate_revision);
                            graph_failure(
                                &meta,
                                graph_dependency_error(&meta, request.project_graph),
                            )
                        }
                    }
                }
                ControlCommand::AbortGraph { meta, request } => {
                    let validated = match validate_graph_request(
                        &meta,
                        &request,
                        &graph_transactions.helper_epoch,
                        graph_transactions.committed_revision,
                    ) {
                        Ok(validated) => validated,
                        Err(error) => {
                            let _ = message.reply.send(graph_failure(&meta, error));
                            continue;
                        }
                    };
                    let Some(operation_id) = validated.operation_id else {
                        let _ = message.reply.send(graph_failure(
                            &meta,
                            graph_validation_error(&meta, "mutation"),
                        ));
                        continue;
                    };
                    graph_transactions.observe_engine(validated.engine);
                    let existed = graph_transactions.abort(&operation_id);
                    let _ = dispatch_ui_actor_command(
                        &ui_sender,
                        &ui_proxy,
                        ActorCommand::AbortPluginGraph {
                            operation_id: operation_id.clone(),
                        },
                    )
                    .await;
                    graph_success(
                        &meta,
                        graph_transactions.committed_revision,
                        GraphTransactionValue::Aborted {
                            operation_id,
                            existed,
                            snapshot: graph_transactions.snapshot_with_engine(&audio_engine),
                        },
                    )
                }
                ControlCommand::GraphDeploymentSnapshot { meta } => {
                    match validate_graph_meta(&meta, &graph_transactions.helper_epoch, false) {
                        Ok(validated) => {
                            graph_transactions.observe_engine(validated.engine);
                            graph_success(
                                &meta,
                                graph_transactions.committed_revision,
                                GraphTransactionValue::Snapshot {
                                    snapshot: graph_transactions
                                        .snapshot_with_engine(&audio_engine),
                                },
                            )
                        }
                        Err(error) => graph_failure(&meta, error),
                    }
                }
                ControlCommand::RestoreCommittedGraph { meta, request } => {
                    super::graph_deployment::CommittedGraphRestoration {
                        transactions: &mut graph_transactions,
                        audio_engine: &audio_engine,
                        engine_sender: &engine_sender,
                        graph_build_gate: &graph_build_gate,
                        processors: &processors,
                    }
                    .restore(&meta, &request)
                    .await
                }
                ControlCommand::RunAudioBenchmark {
                    plugin_instance_ids,
                } => {
                    let processors = processors
                        .lock()
                        .map_err(|_| "VST3 processor registry is poisoned".to_owned())
                        .and_then(|processors| {
                            plugin_instance_ids
                                .iter()
                                .map(|instance_id| {
                                    processors
                                        .get(instance_id)
                                        .cloned()
                                        .map(|processor| (instance_id.clone(), processor))
                                        .ok_or_else(|| {
                                            format!(
                                                "audio benchmark VST3 instance `{instance_id}` is not loaded"
                                            )
                                        })
                                })
                                .collect::<Result<Vec<_>, _>>()
                        });
                    match processors {
                        Err(message) => control_error! { message },
                        Ok(processors) => {
                            match tokio::task::spawn_blocking(move || {
                                engine::run_audio_benchmark(processors)
                            })
                            .await
                            {
                                Ok(Ok(report)) => ControlResult::AudioBenchmark { report },
                                Ok(Err(message)) => control_error! { message },
                                Err(error) => control_error! {
                                    message: format!(
                                        "audio benchmark worker did not complete: {error}"
                                    ),
                                },
                            }
                        }
                    }
                }
                _ => control_error! {
                    message: "unsupported VST3 actor command".into(),
                },
            },
        };
        let _ = message.reply.send(result);
    }
}

async fn dispatch_ui_actor_command(
    sender: &std_mpsc::SyncSender<ActorRequest>,
    proxy: &UiMailboxWaker,
    command: ActorCommand,
) -> ControlResult {
    let (reply, response) = oneshot::channel();
    forward_to_ui(sender, proxy, ActorRequest { command, reply }).await;
    response.await.unwrap_or_else(|_| {
        control_error! {
            message: "VST3 main-thread actor dropped its response".into(),
        }
    })
}

pub(in crate::runtime) async fn dispatch_actor(
    sender: &mpsc::Sender<ActorRequest>,
    command: ControlCommand,
) -> ControlResult {
    let (reply, response) = oneshot::channel();
    if sender
        .send(ActorRequest {
            command: ActorCommand::Control(command),
            reply,
        })
        .await
        .is_err()
    {
        return control_error! {
            message: "audio-host actor stopped".into(),
        };
    }
    response.await.unwrap_or_else(|_| {
        control_error! {
            message: "audio-host actor dropped its response".into(),
        }
    })
}

pub(in crate::runtime) async fn dispatch_parameter(
    sender: &mpsc::Sender<ActorRequest>,
    command: heron_dsp_runtime::protocol::ParameterCommand,
) -> ControlResult {
    let (reply, response) = oneshot::channel();
    if sender
        .send(ActorRequest {
            command: ActorCommand::Parameter(command),
            reply,
        })
        .await
        .is_err()
    {
        return control_error! {
            message: "audio-host parameter actor stopped".into(),
        };
    }
    response.await.unwrap_or_else(|_| {
        control_error! {
            message: "audio-host parameter actor dropped its response".into(),
        }
    })
}
