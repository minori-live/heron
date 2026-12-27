use super::{
    Session,
    controls::{Sheet, Workspace},
    labels,
    worker::State,
};
use crate::{app::action, i18n::message};
use heron_audio_host::runtime::embedded::EmbeddedAudioHost;
use heron_dsp_runtime::protocol::{
    CHANNEL_GAIN_FULL_RANGE_TOKEN, ParameterCommand, ParameterGesture, ParameterTargetKind,
    SEND_LEVEL_FULL_RANGE_TOKEN,
};
use heron_native_ui::{
    palette,
    strip::{self, Layout, Strip},
};
use heron_project_document::live::*;
use nsh_core::prelude::*;
use std::rc::Rc;
mod routes;
pub(super) use routes::{remove, routes};

fn channel_field(id: &str, field: ChannelField) -> Field {
    Field::Channel {
        id: id.into(),
        field,
    }
}
fn value(state: &State, field: &Field) -> f64 {
    state
        .rig
        .fields
        .get(field)
        .and_then(|r| match r.value {
            FieldValue::Scalar(n) => Some(n),
            _ => None,
        })
        .unwrap_or(0.)
}
fn meter(s: &Session, handle: u32) -> (f32, f32, bool) {
    s.meters.with(|all| {
        all.iter()
            .find(|m| m.runtime_handle == handle)
            .map_or((0., 0., false), |m| (m.post_left, m.post_right, m.clipped))
    })
}
fn continuous(s: Rc<Session>, state: &State, field: Field, name: String) -> AnyElement {
    let initial = value(state, &field);
    let (target, handle, token, min, max) = match &field {
        Field::Channel {
            id,
            field: ChannelField::GainDb,
        } => (
            ParameterTargetKind::MixerChannel,
            EmbeddedAudioHost::mixer_channel_handle(id),
            CHANNEL_GAIN_FULL_RANGE_TOKEN,
            -90.,
            12.,
        ),
        Field::Channel {
            id,
            field: ChannelField::Pan,
        } => (
            ParameterTargetKind::MixerChannel,
            EmbeddedAudioHost::mixer_channel_handle(id),
            1,
            -1.,
            1.,
        ),
        Field::SendLevelDb { id } => (
            ParameterTargetKind::MixerSend,
            EmbeddedAudioHost::mixer_send_handle(id),
            SEND_LEVEL_FULL_RANGE_TOKEN,
            -90.,
            12.,
        ),
        _ => return view().into_element(),
    };
    let running = state.running;
    let preview = s.clone();
    let change = move |n: f64| {
        if running && !preview.busy.get_untracked() {
            let host = &preview.audio.host;
            host.enqueue_parameter(ParameterCommand {
                session_epoch: host.session_epoch(),
                sequence: host.next_parameter_sequence(),
                target_kind: target,
                runtime_handle: handle,
                parameter_token: token,
                target_generation: 1,
                value: ((n - min) / (max - min)).clamp(0., 1.),
                gesture: ParameterGesture::Perform,
            });
        }
    };
    let commit = s.clone();
    let end = move |n| commit.set(field.clone(), Some(FieldValue::Scalar(n)));
    if target == ParameterTargetKind::MixerSend {
        strip::send_level(name, initial, palette().midi, change, end).into_element()
    } else if token == 1 {
        strip::pan(name, initial, change, end).into_element()
    } else {
        strip::fader(name, initial, change, end, move || {
            if running {
                meter(&s, handle)
            } else {
                (0., 0., false)
            }
        })
        .into_element()
    }
}

fn switch(
    s: Rc<Session>,
    state: &State,
    field: Field,
    title: String,
    glyph: &'static str,
    color: u32,
) -> AnyElement {
    let enabled = value(state, &field) != 0.;
    strip::state_button(title, glyph, enabled, color, move || {
        s.set(
            field.clone(),
            Some(FieldValue::Scalar(if enabled { 0. } else { 1. })),
        )
    })
    .into_element()
}
fn open(w: Workspace, channel: String, sheet: Sheet) -> impl Fn() {
    move || {
        w.channel.set(channel.clone());
        w.sheet.set(Some(sheet))
    }
}
fn channel_strip(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
    c: &LiveChannel,
    layout: Layout,
) -> AnyElement {
    let p = palette();
    let track = |f| channel_field(&c.id, f);
    let project = !state.running && state.layer == "project";
    let (kind, color) = match c.kind {
        ChannelKind::Audio => ("Audio", 0x5996ed),
        ChannelKind::Instrument => ("Instrument", p.midi),
        ChannelKind::Aux => ("Aux", p.warning),
        ChannelKind::Master => ("Master", 0x9687f3),
        ChannelKind::Output => ("Output", 0xed82a0),
    };
    let color = state.rig.colors.get(&c.id).copied().unwrap_or(color);
    let inputs = state
        .rig
        .inputs
        .get(&c.id)
        .into_iter()
        .flatten()
        .map(u32::to_string)
        .collect::<Vec<_>>();
    let input = if let Some(route) = state.rig.midi.get(&c.id) {
        route.port_name.clone()
    } else if !inputs.is_empty() {
        format!("IN {}", inputs.join("–"))
    } else {
        message("No input")
    };
    let fixed = matches!(
        c.kind,
        ChannelKind::Master | ChannelKind::Output | ChannelKind::Aux
    );
    let input = if fixed {
        strip::indicator(message(match c.kind {
            ChannelKind::Master => "Global",
            ChannelKind::Output => "Mix bus",
            _ => "Bus",
        }))
        .into_element()
    } else {
        let target = c.id.clone();
        let label = format!("{} · {}", c.name, message("Input"));
        let routing = move || {
            strip::menu_action(
                message("Input routing"),
                open(w, target.clone(), Sheet::Routing),
            )
            .into_element()
        };
        if c.kind == ChannelKind::Audio && !inputs.is_empty() {
            let selected = state.rig.inputs[&c.id].clone();
            let id = c.id.clone();
            let edit = s.clone();
            let toggle = strip::format_toggle(selected.len() == 2, project, move || {
                let first = selected[0];
                let first_pair = 1 + (first.saturating_sub(1) / 2) * 2;
                let inputs = if selected.len() == 2 {
                    vec![first]
                } else {
                    vec![first_pair, first_pair + 1]
                };
                edit.edit(vec![LiveEdit::Rig(RigEdit::SetHardwareInput {
                    channel: id.clone(),
                    inputs,
                })])
            });
            strip::input_capsule(strip::input_button(label, input, routing), toggle).into_element()
        } else {
            strip::menu_button(label, input, None, routing).into_element()
        }
    };
    let mut inserts = view().gap(px(2.));
    for plug in state.rig.plugins.iter().filter(|pl| pl.channel == c.id) {
        let name = plug
            .locator
            .artifact_path
            .strip_prefix("builtin:")
            .map(str::to_owned)
            .unwrap_or_else(|| {
                std::path::Path::new(&plug.locator.artifact_path)
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| plug.locator.native_id.clone())
            });
        let edit = s.clone();
        let id = plug.id.clone();
        let channel = c.id.clone();
        inserts = inserts.child(
            view()
                .flex_row()
                .gap(px(2.))
                .child(switch(
                    s.clone(),
                    state,
                    Field::PluginEnabled {
                        id: plug.id.clone(),
                    },
                    format!("{name} · {}", message("Enabled")),
                    "⏻",
                    p.meter,
                ))
                .child(view().flex_1().child(strip::slot(name, move || {
                    w.channel.set(channel.clone());
                    w.sheet.set(Some(Sheet::Parameters));
                    let id = id.clone();
                    edit.run(move |s| async move { super::parameters::inspect(&s, id).await })
                }))),
        );
    }
    if c.kind == ChannelKind::Master {
        inserts = inserts.child(strip::indicator(message("No insert")));
    } else if project {
        inserts = inserts.child(strip::empty_slot(
            message("Add plug-in"),
            false,
            open(w, c.id.clone(), Sheet::Insert),
        ));
    }
    let mut sends = view().gap(px(2.));
    for send in state.rig.sends.iter().filter(|x| x.source == c.id) {
        let name = labels::channel(&state.rig, &send.destination).to_string();
        sends = sends.child(
            view()
                .flex_row()
                .gap(px(2.))
                .items_center()
                .child(continuous(
                    s.clone(),
                    state,
                    Field::SendLevelDb {
                        id: send.id.clone(),
                    },
                    format!("{name} · {}", message("Send dB")),
                ))
                .child(
                    view()
                        .flex_1()
                        .child(strip::slot(name, open(w, c.id.clone(), Sheet::Routing))),
                ),
        );
    }
    if project && !matches!(c.kind, ChannelKind::Output | ChannelKind::Master) {
        sends = sends.child(strip::popup(
            strip::empty_slot(format!("{} · {}", message("Add send"), c.name), true, || {}),
            routes::destination_menu(s.clone(), w, c.id.clone(), true),
        ));
    }
    if matches!(c.kind, ChannelKind::Master | ChannelKind::Output) {
        sends = sends.child(strip::indicator(message("No send")));
    }
    let output = if c.kind == ChannelKind::Output {
        state
            .rig
            .outputs
            .get(&c.id)
            .map(|ports| {
                format!(
                    "HW {}",
                    ports
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join("–")
                )
            })
            .unwrap_or_else(|| message("No output"))
    } else {
        c.output
            .as_ref()
            .map(|id| labels::channel(&state.rig, id).to_owned())
            .unwrap_or_else(|| {
                message(if c.kind == ChannelKind::Master {
                    "Global"
                } else {
                    "No output"
                })
            })
    };
    let output = if project && !matches!(c.kind, ChannelKind::Output | ChannelKind::Master) {
        strip::menu_button(
            format!("{} · {}", c.name, message("Output")),
            output,
            None,
            routes::destination_menu(s.clone(), w, c.id.clone(), false),
        )
        .into_element()
    } else {
        strip::slot(output, open(w, c.id.clone(), Sheet::Routing)).into_element()
    };
    let pan = continuous(
        s.clone(),
        state,
        track(ChannelField::Pan),
        format!("{} · {}", c.name, message("Pan")),
    );
    let fader = continuous(
        s.clone(),
        state,
        track(ChannelField::GainDb),
        format!("{} · {}", c.name, message("Volume")),
    );
    let mut controls = view().flex_row().justify_center().gap(px(3.)).child(switch(
        s.clone(),
        state,
        track(ChannelField::Mute),
        format!("{} · {}", c.name, message("Mute")),
        "M",
        p.mute,
    ));
    if c.kind != ChannelKind::Master {
        controls = controls.child(switch(
            s.clone(),
            state,
            track(ChannelField::Solo),
            format!("{} · {}", c.name, message("Solo")),
            "S",
            p.warning,
        ));
    }
    let mut input_controls = view().h(px(20.)).flex_row().justify_end().items_center();
    if matches!(c.kind, ChannelKind::Audio | ChannelKind::Instrument) && project {
        let id = c.id.clone();
        let session = s.clone();
        let enabled = state.rig.monitoring.contains(&id);
        input_controls = input_controls.child(strip::state_button(
            message("Input monitoring"),
            "I",
            enabled,
            p.input,
            move || {
                session.edit(vec![LiveEdit::Rig(RigEdit::SetMonitoring {
                    channel: id.clone(),
                    enabled: !enabled,
                })])
            },
        ));
    }
    let channel = c.id.clone();
    let channel_strip = Strip {
        name: c.name.clone(),
        kind: message(kind),
        background: match c.kind {
            ChannelKind::Master => p.mix_master,
            ChannelKind::Aux => p.mix_aux,
            _ => p.mix_section,
        },
        color,
        selected: w.channel.get() == channel,
        input,
        inserts: inserts.into_element(),
        sends: sends.into_element(),
        output,
        pan,
        fader,
        controls: view()
            .gap(px(4.))
            .child(input_controls)
            .child(controls)
            .into_element(),
        select: Rc::new(move || w.channel.set(channel.clone())),
    };
    let has_inserts = c.kind != ChannelKind::Master;
    let can_delete = project
        && has_inserts
        && (c.kind != ChannelKind::Output
            || state
                .rig
                .channels
                .iter()
                .filter(|v| v.kind == ChannelKind::Output)
                .count()
                > 1);
    let menu_channel = c.id.clone();
    let name = c.name.clone();
    let color_owner = s.clone();
    let menu = Some(
        view()
            .w(px(21.))
            .child(strip::channel_menu(name.clone(), move || {
                let mut v = view()
                    .gap_1()
                    .child(text(name.clone()).text_xs())
                    .child(has_inserts.then(|| {
                        strip::menu_action(
                            message("Plug-in rack"),
                            open(w, menu_channel.clone(), Sheet::Insert),
                        )
                    }))
                    .child(strip::menu_action(
                        message("Routing"),
                        open(w, menu_channel.clone(), Sheet::Routing),
                    ));
                if project {
                    let owner = color_owner.clone();
                    let id = menu_channel.clone();
                    v = v.child(strip::channel_color(
                        message("Channel color"),
                        color,
                        move |rgb| {
                            owner.edit(vec![LiveEdit::Rig(RigEdit::SetChannelColor {
                                channel: id.clone(),
                                rgb: Some(rgb),
                            })])
                        },
                    ));
                }
                if can_delete {
                    v = v.child(strip::menu_action(
                        message("Delete channel"),
                        open(w, menu_channel.clone(), Sheet::RemoveChannel),
                    ));
                }
                v.into_element()
            }))
            .into_element(),
    );
    if project {
        let id = c.id.clone();
        strip::strip_with_name(
            channel_strip,
            layout,
            menu,
            Rc::new(move |name| {
                s.edit(vec![LiveEdit::Rig(RigEdit::RenameChannel {
                    channel: id.clone(),
                    name,
                })])
            }),
        )
        .into_element()
    } else {
        strip::strip_with_menu(channel_strip, layout, menu).into_element()
    }
}

pub(super) fn panel(s: Rc<Session>, state: &State, w: Workspace) -> impl IntoElement + use<> {
    let p = palette();
    let mut head = view()
        .h(px(42.))
        .px(px(9.))
        .gap_1()
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.surface))
        .child(strip::mixer_title(message("Mixer")));
    if !state.running && state.layer == "project" {
        for (name, kind) in [
            ("Audio", ChannelKind::Audio),
            ("Instrument", ChannelKind::Instrument),
            ("Aux", ChannelKind::Aux),
            ("Output", ChannelKind::Output),
        ] {
            let s = s.clone();
            head = head.child(strip::add_channel_button(
                message(name),
                format!("{} {}", message("Add"), message(name)),
                move || {
                    let Ok(st) = s.current() else { return };
                    let first = st
                        .rig
                        .channels
                        .iter()
                        .find(|c| c.kind == ChannelKind::Output)
                        .map(|c| c.id.clone());
                    let count = st.rig.channels.iter().filter(|c| c.kind == kind).count() + 1;
                    let id = s.operation();
                    let mut edits = Vec::new();
                    let mut title = format!("{} {count}", message(name));
                    let out = if kind == ChannelKind::Output {
                        let next = (1..32).step_by(2).find(|n| {
                            !st.rig
                                .outputs
                                .values()
                                .flatten()
                                .any(|p| p == n || *p == n + 1)
                        });
                        let Some(port) = next else {
                            s.status.set(message("All output pairs are assigned"));
                            return;
                        };
                        edits.push(LiveEdit::Rig(RigEdit::AssignOutput {
                            channel: id.clone(),
                            ports: vec![port, port + 1],
                        }));
                        title = format!("{} {port}–{}", message(name), port + 1);
                        None
                    } else {
                        first
                    };
                    if kind == ChannelKind::Audio {
                        edits.push(LiveEdit::Rig(RigEdit::SetHardwareInput {
                            channel: id.clone(),
                            inputs: vec![1, 2],
                        }));
                        edits.push(LiveEdit::Rig(RigEdit::SetMonitoring {
                            channel: id.clone(),
                            enabled: false,
                        }));
                    }
                    edits.insert(
                        0,
                        LiveEdit::Rig(RigEdit::AddChannel(LiveChannel {
                            id: id.clone(),
                            name: title,
                            kind: kind.clone(),
                            output: out,
                        })),
                    );
                    s.run(move |s| async move {
                        let rev = s.current()?.rig.revision;
                        let op = s.operation();
                        s.worker()?.with(move |d| d.edit(rev, &op, &edits)).await?;
                        w.channel.set(id);
                        Ok(())
                    })
                },
            ));
        }
    }
    for (redo, enabled, name) in [
        (false, state.history.0, "Undo mixer change"),
        (true, state.history.1, "Redo mixer change"),
    ] {
        let s = s.clone();
        head = head.child(strip::history_button(
            message(name),
            redo,
            !state.running && enabled,
            move || s.history(redo),
        ));
    }
    let state = state.clone();
    let editable = !state.running && state.layer == "project";
    let layout = Layout {
        inserts: state
            .rig
            .channels
            .iter()
            .map(|c| {
                state
                    .rig
                    .plugins
                    .iter()
                    .filter(|pl| pl.channel == c.id)
                    .count()
            })
            .max()
            .unwrap_or(0)
            + usize::from(editable),
        sends: state
            .rig
            .channels
            .iter()
            .map(|c| {
                state
                    .rig
                    .sends
                    .iter()
                    .filter(|se| se.source == c.id)
                    .count()
            })
            .max()
            .unwrap_or(0)
            + usize::from(editable),
    };
    view()
        .w_full()
        .h_full()
        .bg(rgb(p.surface))
        .child(head)
        .child(dynamic(move || {
            let mut channels: Vec<_> = state.rig.channels.iter().collect();
            channels.sort_by_key(|c| match c.kind {
                ChannelKind::Audio => 0,
                ChannelKind::Instrument => 1,
                ChannelKind::Aux => 2,
                ChannelKind::Master => 3,
                ChannelKind::Output => 4,
            });
            let strips = channels
                .into_iter()
                .map(|c| channel_strip(s.clone(), &state, w, c, layout))
                .collect();
            strip::console_at(
                layout,
                strips,
                [
                    "Input", "Audio FX", "Sends", "Output", "Pan", "Volume", "", "Channel",
                ]
                .map(message),
                s.mixer_scroll.clone(),
            )
        }))
}

pub(super) fn master(
    s: Rc<Session>,
    state: &State,
    viewport: Signal<f32>,
) -> impl IntoElement + use<> {
    let handle = EmbeddedAudioHost::mixer_channel_handle("master");
    let gain = value(state, &channel_field("master", ChannelField::GainDb));
    let running = state.running;
    let read = s.clone();
    let preview = s.clone();
    heron_native_ui::master::gain(
        viewport,
        message("Master volume"),
        move || gain,
        move || {
            if running {
                let (l, r, _) = meter(&read, handle);
                l.max(r)
            } else {
                0.
            }
        },
        move |db| {
            if running {
                let host = &preview.audio.host;
                host.enqueue_parameter(ParameterCommand {
                    session_epoch: host.session_epoch(),
                    sequence: host.next_parameter_sequence(),
                    target_kind: ParameterTargetKind::MixerChannel,
                    runtime_handle: handle,
                    parameter_token: CHANNEL_GAIN_FULL_RANGE_TOKEN,
                    target_generation: 1,
                    value: ((db + 90.) / 102.).clamp(0., 1.),
                    gesture: ParameterGesture::Perform,
                });
            }
        },
        move |db| {
            s.set(
                channel_field("master", ChannelField::GainDb),
                Some(FieldValue::Scalar(db)),
            )
        },
    )
}
