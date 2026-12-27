use crate::{
    app::dialog,
    audio::AudioSession,
    i18n::{caption, formatted, message},
    live, studio,
    tasks::WindowTasks,
};
use heron_dsp_runtime::protocol::{
    AudioDevice, AudioDeviceRecovery, AudioDeviceRecoveryPhase as Phase, AudioEngineConfig,
    ControlCommand, ControlResult, HostEvent, TransportControl, TransportState,
};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_base::{SelectEntry, SelectItem, select};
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

#[derive(Clone, Copy, PartialEq)]
enum Recording {
    Inactive,
    Finalizing,
    Recoverable,
}

#[derive(Clone, Copy)]
struct Draft {
    input: Signal<String>,
    output: Signal<String>,
    applying: Signal<bool>,
    error: Signal<String>,
    recording: Signal<Recording>,
}

impl Draft {
    fn new() -> Self {
        Self {
            input: signal(String::new()),
            output: signal(String::new()),
            applying: signal(false),
            error: signal(String::new()),
            recording: signal(Recording::Inactive),
        }
    }

    fn reset(self, config: &AudioEngineConfig) {
        self.error.set(String::new());
        self.recording.set(Recording::Inactive);
        self.input.set(config.input_device_id.clone());
        self.output.set(config.output_device_id.clone());
    }
}

struct Recovery {
    audio: Arc<AudioSession>,
    studio: Rc<studio::Session>,
    live_mode: Signal<bool>,
    live: Rc<live::Session>,
    active: Signal<bool>,
    status: Signal<String>,
    state: Signal<Option<AudioDeviceRecovery>>,
    draft: Draft,
    busy: Cell<bool>,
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
            self.draft.reset(&next.original_config);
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
                self.draft.recording.set(Recording::Finalizing);
                return Ok(());
            }
            let mut recoverable = self.draft.recording.get_untracked() == Recording::Recoverable;
            self.draft.recording.set(Recording::Finalizing);
            if let Err(error) = self.studio.finish_capture().await {
                recoverable |= self.studio.state.with_untracked(|snapshot| {
                    snapshot.as_ref().is_some_and(|s| {
                        s.takes.iter().any(|take| !take.placed)
                            || s.midi_takes.iter().any(|take| !take.placed)
                    })
                });
                self.status.set(error);
            }
            self.draft.recording.set(if recoverable {
                Recording::Recoverable
            } else {
                Recording::Inactive
            });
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
        self.draft.applying.set(true);
        self.draft.error.set(String::new());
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
                    config.input_device_id = s.draft.input.get_untracked();
                    config.output_device_id = s.draft.output.get_untracked();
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
                s.draft.error.set(error.clone());
                s.status.set(error)
            }
            s.draft.applying.set(false);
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

type Snapshot = Signal<Option<AudioDeviceRecovery>>;

fn choices(
    state: Snapshot,
    draft: Draft,
    input: bool,
    locked: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let selection = if input { draft.input } else { draft.output };
    let label = if input {
        "Input device"
    } else {
        "Output device"
    };
    // Keep the chosen device visible across candidate refreshes. An unavailable
    // entry is a disabled option, never an implicit fallback to the first item.
    let options = computed(move || {
        state.with(|current| {
            let Some(s) = current else { return Vec::new() };
            let devices = if input {
                &s.candidates.inputs
            } else {
                &s.candidates.outputs
            };
            let selected = selection.get();
            let mut items = Vec::new();
            if !selected.is_empty() && !devices.iter().any(|d| d.id == selected) {
                let title = formatted("{device} — unavailable", &[("device", selected.clone())]);
                items.push(SelectItem::new(selected, title).disabled(true));
            }
            items.extend(
                devices
                    .iter()
                    .map(|d| SelectItem::new(d.id.clone(), d.name.clone())),
            );
            items
        })
    });
    let title = computed(move || {
        let selected = selection.get();
        options.with(|items| {
            items
                .iter()
                .find(|item| item.value.as_ref() == selected)
                .map(|item| item.title.to_string())
                .unwrap_or_else(|| message("No devices available"))
        })
    });
    view()
        .gap(px(8.))
        .child(caption(label).text_size(px(14.)).font_weight(FontWeight::MEDIUM))
        .child(dynamic(move || {
            let items = options.get();
            let empty = items.iter().all(|item| item.disabled);
            let p = palette();
            select()
                .disabled(move || locked() || empty)
                .searchable(items.len() > 20)
                .search_accessibility_label(message(label))
                .items(items)
                .value(move || Some(SharedString::from(selection.get())))
                .accessibility_label(message(label))
                .trigger(view().w_full().h(px(40.)).px(px(12.))
                    .rounded(px(10.)).border_1().border_color(|| rgb(palette().border))
                    .bg(|| rgb(palette().sunken)).flex_row().gap(px(6.)).items_center()
                    .style_when(move || locked() || empty, |s| s.opacity(0.55))
                    .child(text(move || title.get()).text_size(px(14.)).truncate().flex_1())
                    .child(dynamic(|| glyph(Icon::ChevronDown, 14., palette().muted))))
                .offset(px(4.)).margin(px(8.))
                .popup_class(format!("min-w-[240px] max-w-[520px] p-1 rounded-lg border border-[#{:06x}] bg-[#{:06x}] shadow-lg",p.strong,p.raised))
                .list_class("max-h-[336px]")
                .search_class(format!("h-[28px] shrink-0 px-2 rounded border border-[#{:06x}] focus:border-[#{:06x}] bg-[#{:06x}] text-[12px] text-[#{:06x}]",p.strong,p.action,p.sunken,p.text))
                .item_class(format!("h-[30px] justify-center px-2 rounded focus:bg-[#{:06x}] hover:bg-[#{:06x}] disabled:opacity-50",p.hover,p.hover))
                .render_item(move |item: &SelectEntry| {
                    let key = item.value.clone();
                    view().flex_row().items_center()
                        .child(text(move || if selection.with(|id| id.as_str() == key.as_ref()) { "✓" } else { "" })
                            .text_size(px(13.)).w(px(18.)).text_color(rgb(p.action)))
                        .child(text(item.title.clone()).text_size(px(13.)).text_color(rgb(p.text)).truncate().flex_1())
                })
                .on_change(move |id: &Option<SharedString>| {
                    let Some(id) = id else { return };
                    let asio = state.with_untracked(|s| s.as_ref().is_some_and(|s| s.original_config.backend == "asio"));
                    if asio {
                        draft.input.set(id.to_string());
                        draft.output.set(id.to_string());
                    } else {
                        selection.set(id.to_string());
                    }
                })
        }))
}

fn notice(
    title: &'static str,
    description: &'static str,
    color: u32,
    live: nsh_core::LiveRegion,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_start()
        .gap(px(12.))
        .px(px(16.))
        .py(px(12.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgba((color << 8) | 0x38))
        .bg(rgba((color << 8) | 0x1a))
        .accessibility_live_region(move || live)
        .child(
            view()
                .size(px(10.))
                .mt(px(6.))
                .rounded(px(5.))
                .flex_shrink_0()
                .bg(rgb(color)),
        )
        .child(
            view()
                .min_w(px(0.))
                .flex_1()
                .gap(px(4.))
                .child(
                    caption(title)
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    caption(description)
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .text_color(|| rgb(palette().muted)),
                ),
        )
}

fn recovery_prompt(
    state: Snapshot,
    draft: Draft,
    decide: impl Fn(bool) + Clone + 'static,
) -> impl IntoElement {
    let phase = computed(move || state.with(|s| s.as_ref().map(|s| s.phase)));
    let applying = move || draft.applying.get() || phase.get() == Some(Phase::ApplyingSelection);
    let locked = move || {
        applying()
            || matches!(phase.get(), None | Some(Phase::WaitingForAuthorization))
            || draft.recording.get() == Recording::Finalizing
    };
    let restored = move || phase.get() == Some(Phase::OriginalRestored);
    let body = view().gap(px(16.))
        .child(dynamic(move || {
            let (title, help, color, live) = if draft.recording.get() == Recording::Finalizing {
                ("Safely saving the recording",
                    "Device changes are disabled until captured media is finalized or secured for recovery.",
                    palette().warning_fill, nsh_core::LiveRegion::Assertive)
            } else if restored() {
                ("Audio has been restored",
                    "The original devices are running again. Confirm them or choose replacements.",
                    palette().meter, nsh_core::LiveRegion::Polite)
            } else if draft.recording.get() == Recording::Recoverable {
                ("Captured media is recoverable",
                    "The take was not committed, but its recovery material has been preserved.",
                    palette().danger, nsh_core::LiveRegion::Assertive)
            } else {
                return None;
            };
            Some(notice(title, help, color, live))
        }))
        .child(text(move || state.with(|snapshot| snapshot.as_ref().map_or_else(String::new, |s|
            formatted("Backend: {backend}", &[("backend", s.original_config.backend.clone())]))))
            .text_size(px(14.)).line_height(px(21.)).text_color(|| rgb(palette().subtle)))
        .child(choices(state, draft, true, locked))
        .child(choices(state, draft, false, locked))
        .child(when(
            move || !applying() && (phase.get() == Some(Phase::SelectionFailed) || !draft.error.with(String::is_empty)),
            move || text(move || {
                if phase.get() == Some(Phase::SelectionFailed) {
                    message("The selected devices could not be opened. Your selection is preserved so you can retry.")
                } else {
                    draft.error.get()
                }
            }).text_size(px(14.)).line_height(px(21.)).text_color(|| rgb(palette().danger))
                .accessibility_live_region(|| nsh_core::LiveRegion::Assertive),
        ));
    let keep = decide.clone();
    let actions = dialog::actions()
        .child(when(restored, move || {
            let keep = keep.clone();
            dialog::secondary("Keep restored devices", move || keep(true)).disabled(locked)
        }))
        .child(
            when(applying, || {
                dialog::primary("Loading…", || {}).disabled(true)
            })
            .otherwise(move || {
                let decide = decide.clone();
                dialog::primary("Use selected devices", move || decide(false)).disabled(move || {
                    locked()
                        || state.with(|s| {
                            s.as_ref().is_none_or(|s| {
                                let mut config = s.original_config.clone();
                                config.input_device_id = draft.input.get();
                                config.output_device_id = draft.output.get();
                                !valid_selection(
                                    &s.candidates.inputs,
                                    &s.candidates.outputs,
                                    &config,
                                )
                            })
                        })
                })
            }),
        );
    dialog::form(
        dialog::Header {
            title: || message("Choose how to restore audio"),
            category: "Audio device lost",
            description: message(
                "Heron stopped using the unavailable device. Choose devices from the same backend to continue.",
            ),
        },
        608.,
        || true,
        || {},
        body,
        Some(actions.into_element()),
    )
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
        draft: Draft::new(),
        busy: Cell::new(false),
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
    let active_recovery = computed(move || state.with(|s| s.as_ref().map(|v| v.recovery_id)));
    dynamic(move || {
        let panel = panel.clone();
        active_recovery
            .get()
            .map(|_| recovery_prompt(state, panel.draft, move |keep| panel.decide(keep)))
    })
}

#[cfg(test)]
mod tests;
