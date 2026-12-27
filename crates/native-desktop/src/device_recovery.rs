use crate::{
    app::dialog,
    audio::AudioSession,
    i18n::{caption, message},
    live, studio,
    tasks::WindowTasks,
};
use heron_dsp_runtime::protocol::{
    AudioDevice, AudioDeviceRecovery, AudioDeviceRecoveryPhase as Phase, AudioEngineConfig,
    ControlCommand, ControlResult, HostEvent, TransportControl, TransportState,
};
use heron_native_ui::{choice, palette};
use nsh_core::prelude::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

struct Intent {
    project: Option<PathBuf>,
    transport: TransportState,
    revision: u64,
}

struct Recovery {
    audio: Arc<AudioSession>,
    studio: Rc<studio::Session>,
    live_mode: Signal<bool>,
    live: Rc<live::Session>,
    active: Signal<bool>,
    status: Signal<String>,
    state: Signal<Option<AudioDeviceRecovery>>,
    input: Signal<String>,
    output: Signal<String>,
    busy: Cell<bool>,
    applying: Signal<bool>,
    error: Signal<String>,
    intent: RefCell<Option<Intent>>,
    restored: Cell<Option<(u64, u64)>>,
    tasks: WindowTasks,
}

async fn recovery_command(
    audio: &AudioSession,
    command: ControlCommand,
) -> Result<Option<AudioDeviceRecovery>, String> {
    match audio.request(command).await? {
        ControlResult::AudioDeviceRecovery { recovery, .. } => Ok(recovery),
        _ => Err(message("Could not read device recovery state")),
    }
}

impl Recovery {
    fn publish(&self, state: Option<AudioDeviceRecovery>) {
        if self.state.with_untracked(|last| *last == state) {
            return;
        }
        self.active.set(state.is_some());
        self.audio
            .recovering_device
            .store(state.is_some(), Ordering::Release);
        if state.is_none() {
            self.intent.take();
            self.restored.set(None);
        }
        self.state.set(state);
    }

    async fn observe(&self) -> Result<(), String> {
        let Some(next) =
            recovery_command(&self.audio, ControlCommand::DeviceRecoverySnapshot).await?
        else {
            self.publish(None);
            return Ok(());
        };
        let fresh = self.state.with_untracked(|last| {
            last.as_ref()
                .is_none_or(|s| s.recovery_id != next.recovery_id)
        });
        if fresh {
            self.error.set(String::new());
            self.input.set(next.original_config.input_device_id.clone());
            self.output
                .set(next.original_config.output_device_id.clone());
            self.restored.set(None);
            self.intent.take();
        }
        self.publish(Some(next.clone()));
        if fresh && !self.live_mode.get_untracked() {
            let revision = self.audio.transport_revision.load(Ordering::Relaxed);
            if let ControlResult::TransportSnapshot { transport } = self
                .audio
                .request(ControlCommand::TransportSnapshot)
                .await?
            {
                self.intent.replace(Some(Intent {
                    project: self.studio.project_path(),
                    transport,
                    revision,
                }));
            }
        }
        if next.phase == Phase::WaitingForAuthorization {
            // Finish recording journals before the backend can tear down its
            // failed streams. The recording coordinator retains failed takes.
            if self.studio.capture_finalizing() {
                return Ok(());
            }
            if let Err(error) = self.studio.finish_capture().await {
                self.status.set(error)
            }
            let next = recovery_command(
                &self.audio,
                ControlCommand::AuthorizeDeviceRecovery {
                    recovery_id: next.recovery_id,
                },
            )
            .await?;
            self.publish(next);
        } else if next.phase == Phase::OriginalRestored
            && self.restored.get() != Some((next.recovery_id, next.attempt_generation))
        {
            self.restore().await?;
            self.restored
                .set(Some((next.recovery_id, next.attempt_generation)));
        }
        Ok(())
    }

    async fn restore(&self) -> Result<(), String> {
        // The engine retains the committed Live graph. Publishing a Studio
        // arrangement in Perform would replace the musician's active patch.
        if self.live_mode.get_untracked() {
            return Ok(());
        }
        self.studio.restore_device_graph().await?;
        let intent = self.intent.take();
        let Some(intent) = intent else { return Ok(()) };
        if intent.project != self.studio.project_path()
            || intent.revision != self.audio.transport_revision.load(Ordering::Relaxed)
        {
            return Ok(());
        }
        let t = intent.transport;
        self.audio
            .request(ControlCommand::Transport {
                command: TransportControl {
                    kind: "set-loop".into(),
                    position_frames: None,
                    loop_enabled: Some(t.loop_enabled),
                    loop_start_tick: t.loop_start_tick,
                    loop_end_tick: t.loop_end_tick,
                },
            })
            .await?;
        let rate = self.audio.host.telemetry().sample_rate;
        let position = i128::from(t.position_frames) * i128::from(rate.max(1))
            / i128::from(t.sample_rate.max(1));
        self.audio
            .position_transport(
                "seek",
                Some(i64::try_from(position).map_err(|_| "Transport position out of range")?),
            )
            .await?;
        if matches!(t.state.as_str(), "playing" | "waiting") {
            self.audio.transport("play").await?;
        }
        Ok(())
    }

    fn decide(self: &Rc<Self>, original: bool) {
        let Some(state) = self.state.get_untracked() else {
            return;
        };
        if self.busy.replace(true) {
            return;
        }
        self.applying.set(true);
        self.error.set(String::new());
        let s = self.clone();
        self.tasks.spawn(async move {
            let result: Result<(), String> = async {
                let id = state.recovery_id;
                if original {
                    if s.restored.get() != Some((id, state.attempt_generation)) {
                        s.restore().await?;
                    }
                    recovery_command(
                        &s.audio,
                        ControlCommand::KeepRestoredDevice { recovery_id: id },
                    )
                    .await?;
                    s.publish(None);
                } else {
                    let mut config = state.original_config;
                    config.input_device_id = s.input.get_untracked();
                    config.output_device_id = s.output.get_untracked();
                    if !valid_selection(
                        &state.candidates.inputs,
                        &state.candidates.outputs,
                        &config,
                    ) {
                        return Err(message("Select available input and output devices"));
                    }
                    if s.live_mode.get_untracked() {
                        s.live.check_recovery_device(&config).await?;
                    }
                    recovery_command(
                        &s.audio,
                        ControlCommand::SelectDeviceRecovery {
                            recovery_id: id,
                            config: config.clone(),
                        },
                    )
                    .await?;
                    let result = s.restore().await;
                    s.publish(None);
                    result?;
                    if !s.live_mode.get_untracked() {
                        s.studio.recovered_device.set(Some(config.clone()));
                        crate::devices::save_replacement(config).await?;
                    }
                }
                Ok(())
            }
            .await;
            if let Err(error) = result {
                s.error.set(error.clone());
                s.status.set(error)
            }
            s.applying.set(false);
            s.busy.set(false);
        })
    }
}

fn valid_selection(
    inputs: &[AudioDevice],
    outputs: &[AudioDevice],
    config: &AudioEngineConfig,
) -> bool {
    inputs.iter().any(|d| d.id == config.input_device_id)
        && outputs.iter().any(|d| d.id == config.output_device_id)
        && (config.backend != "asio" || config.input_device_id == config.output_device_id)
}

fn choices(panel: &Recovery, input: bool, asio: bool) -> impl IntoElement + use<> {
    let (left, right, state) = (panel.input, panel.output, panel.state);
    let selection = if input { left } else { right };
    let label = if input { "Input" } else { "Output" };
    // A change in recovery phase must not rebuild the pickers or steal focus.
    let options = computed(move || {
        state.with(|current| {
            let Some(s) = current else { return Vec::new() };
            let list = if input {
                &s.candidates.inputs
            } else {
                &s.candidates.outputs
            };
            list.iter()
                .map(|d| (d.id.clone(), d.name.clone()))
                .collect::<Vec<_>>()
        })
    });
    view()
        .gap(px(6.))
        .child(
            caption(label)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(|| rgb(palette().muted)),
        )
        .child(dynamic(move || {
            let list = options.get();
            if list.is_empty() {
                return view()
                    .h(px(32.))
                    .justify_center()
                    .child(
                        caption("No devices available")
                            .text_size(px(13.))
                            .text_color(|| rgb(palette().muted)),
                    )
                    .into_element();
            }
            choice(message(label), list, selection.get(), move |id| {
                if asio {
                    left.set(id.clone());
                    right.set(id);
                } else {
                    selection.set(id);
                }
            })
            .into_element()
        }))
}

fn recovery_prompt(panel: Rc<Recovery>, asio: bool) -> impl IntoElement {
    let (state, applying, error) = (panel.state, panel.applying, panel.error);
    let (input, output) = (panel.input, panel.output);
    let phase = computed(move || state.with(|v| v.as_ref().map(|s| s.phase)));
    let waiting = move || {
        applying.get()
            || matches!(
                phase.get(),
                None | Some(Phase::WaitingForAuthorization | Phase::ApplyingSelection)
            )
    };
    let summary = move || {
        message(match phase.get() {
            Some(Phase::WaitingForAuthorization) => "Finishing active recording",
            Some(Phase::WaitingForChange) => "Waiting for the original audio device",
            Some(Phase::AttemptingOriginal) => "Reconnecting the original audio device",
            Some(Phase::OriginalRestored) => "Original audio device reconnected",
            Some(Phase::ApplyingSelection) => "Opening the selected devices",
            Some(Phase::SelectionFailed) => "The replacement device could not be opened",
            None => return String::new(),
        })
    };
    let visible = signal(true);
    dynamic(move || {
        if !visible.get() {
            return view()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(16.))
                .py(px(6.))
                .bg(|| rgb(palette().surface))
                .child(
                    text(summary)
                        .flex_1()
                        .text_size(px(13.))
                        .text_color(|| rgb(palette().warning)),
                )
                .child(dialog::secondary("Audio devices", move || {
                    visible.set(true)
                }))
                .into_element();
        }
        let keep = panel.clone();
        let select = panel.clone();
        let body = view()
            .gap(px(14.))
            .child(
                text(summary)
                    .text_size(px(13.))
                    .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
            )
            .child(
                view()
                    .gap(px(12.))
                    .disabled(waiting)
                    .child(choices(&panel, true, asio))
                    .child(choices(&panel, false, asio)),
            )
            .child(when(
                move || !error.with(String::is_empty),
                move || {
                    text(move || error.get())
                        .text_size(px(12.))
                        .text_color(|| rgb(palette().record))
                },
            ))
            .child(
                dialog::actions()
                    .child(
                        dialog::secondary("Keep restored device", move || keep.decide(true))
                            .disabled(move || {
                                applying.get() || phase.get() != Some(Phase::OriginalRestored)
                            }),
                    )
                    .child(
                        dialog::primary("Use selected devices", move || select.decide(false))
                            .disabled(move || {
                                waiting()
                                    || state.with(|s| {
                                        s.as_ref().is_none_or(|s| {
                                            let mut config = s.original_config.clone();
                                            config.input_device_id = input.get();
                                            config.output_device_id = output.get();
                                            !valid_selection(
                                                &s.candidates.inputs,
                                                &s.candidates.outputs,
                                                &config,
                                            )
                                        })
                                    })
                            }),
                    ),
            );
        dialog::guarded(
            "Audio device disconnected",
            510.,
            move || applying.get(),
            move || visible.set(false),
            body,
        )
        .into_element()
    })
}

pub(crate) fn panel(
    audio: Arc<AudioSession>,
    studio: Rc<studio::Session>,
    live_mode: Signal<bool>,
    live: Rc<live::Session>,
    active: Signal<bool>,
    status: Signal<String>,
) -> impl IntoElement {
    let panel = Rc::new(Recovery {
        audio,
        studio,
        live_mode,
        live,
        active,
        status,
        state: signal(None),
        input: signal(String::new()),
        output: signal(String::new()),
        busy: Cell::new(false),
        applying: signal(false),
        error: signal(String::new()),
        intent: RefCell::default(),
        restored: Cell::new(None),
        tasks: WindowTasks::here(),
    });
    let watch = panel.clone();
    panel.tasks.spawn(async move {
        let mut next_reconcile = Instant::now();
        loop {
            timer(Duration::from_millis(180)).await;
            if watch.busy.get() {
                continue;
            }
            let changed = watch
                .audio
                .host
                .drain_events()
                .into_iter()
                .any(|e| matches!(e, HostEvent::AudioDeviceRecoveryChanged { .. }));
            if !changed && Instant::now() < next_reconcile {
                continue;
            }
            next_reconcile = Instant::now() + Duration::from_secs(3);
            watch.busy.set(true);
            if let Err(error) = watch.observe().await {
                watch.status.set(error)
            }
            watch.busy.set(false);
        }
    });
    let state = panel.state;
    let active_recovery = computed(move || {
        state.with(|s| {
            s.as_ref()
                .map(|v| (v.recovery_id, v.original_config.backend == "asio"))
        })
    });
    dynamic(move || {
        active_recovery
            .get()
            .map(|(_, asio)| recovery_prompt(panel.clone(), asio))
    })
}

#[cfg(test)]
mod tests;
