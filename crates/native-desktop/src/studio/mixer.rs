use super::{Edit, Session, Snapshot, plugins, sends};
use crate::i18n::message;
use heron_audio_host::runtime::embedded::EmbeddedAudioHost;
use heron_dsp_runtime::protocol::{
    CHANNEL_GAIN_FULL_RANGE_TOKEN, ParameterCommand, ParameterGesture, ParameterTargetKind,
    SEND_LEVEL_FULL_RANGE_TOKEN,
};
use heron_native_ui::{palette, strip as surface};
use heron_project_document::{Channel, RouteOwner};
use nsh_core::prelude::*;
use std::rc::Rc;

mod details;
mod input;
mod routes;

pub(super) use routes::{route_choices, route_label};

pub(super) fn ordered(state: &Snapshot) -> Vec<&Channel> {
    let mut channels: Vec<_> = state.channels.iter().collect();
    channels.sort_by_key(|ch| match (ch.id.as_str(), ch.kind.as_str()) {
        (_, "audio") => 0,
        ("metronome", _) => 2,
        (_, "instrument") => 1,
        (_, "aux") => 3,
        (_, "master") => 4,
        _ => 5,
    });
    channels
}
pub(crate) fn console(s: Rc<Session>) -> impl IntoElement {
    let scroll = surface::ScrollPosition::default();
    dynamic(move || {
        let state = s.state.get()?;
        let selected = s.selected.get();
        // Remount parameter readouts from the committed snapshot when a gesture settles.
        let busy = s.busy.get();
        let channels = ordered(&state);
        let selected = channels
            .iter()
            .find(|c| c.id == selected)
            .or_else(|| channels.first())
            .map_or("", |ch| ch.id.as_str());
        let layout = surface::Layout {
            inserts: channels
                .iter()
                .map(|ch| {
                    state
                        .plugins
                        .iter()
                        .filter(|p| p.slot.channel == ch.id && !p.slot.instrument)
                        .count()
                })
                .max()
                .unwrap_or_default()
                + 1,
            sends: channels
                .iter()
                .map(|ch| {
                    state
                        .sends
                        .iter()
                        .filter(|send| send.source == ch.id)
                        .count()
                })
                .max()
                .unwrap_or_default()
                + 1,
        };
        let insert_drag = plugins::InsertDrag::new();
        let strips = channels
            .into_iter()
            .map(|ch| channel_strip(s.clone(), &state, ch, layout, selected, &insert_drag))
            .collect();
        Some(
            view()
                .flex_1()
                .overflow_hidden()
                .pointer_events(if busy {
                    nsh_core::PointerEvents::None
                } else {
                    nsh_core::PointerEvents::Auto
                })
                .child(add_controls(s.clone()))
                .child(surface::console_at(
                    layout,
                    strips,
                    [
                        "Input", "Audio FX", "Sends", "Output", "Pan", "Volume", "", "Channel",
                    ]
                    .map(message),
                    scroll.clone(),
                )),
        )
    })
}

pub(super) fn add_channel(s: &Rc<Session>, kind: &str, label: &str) {
    let index = s.state.with_untracked(|state| {
        state.as_ref().map_or(1, |state| {
            state
                .channels
                .iter()
                .filter(|c| c.kind == kind && c.id != "metronome")
                .count()
                + 1
        })
    });
    s.edit(Edit::AddChannel {
        id: format!("{kind}-{}", s.next_operation()),
        name: format!("{} {index}", message(label)),
        kind: kind.into(),
    })
}

fn add_controls(s: Rc<Session>) -> impl IntoElement {
    let p = palette();
    let undo = s.clone();
    let redo = s.clone();
    let history = s
        .state
        .with_untracked(|state| state.as_ref().map(|s| s.history).unwrap_or_default());
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .h(px(42.))
        .px(px(13.))
        .gap(px(6.))
        .bg(rgb(p.surface))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(surface::mixer_title(message("Mixer")))
        .child(
            [
                ("audio", "Audio", "Add audio"),
                ("instrument", "Instrument", "Add instrument"),
                ("aux", "Aux", "Add aux"),
                ("output", "Output", "Add output"),
            ]
            .into_iter()
            .map(|(kind, label, add)| {
                let s = s.clone();
                surface::add_channel_button(message(label), message(add), move || {
                    add_channel(&s, kind, label)
                })
            })
            .collect::<Vec<_>>(),
        )
        .child(surface::history_button(
            message("Undo"),
            false,
            history.0,
            move || undo.edit(Edit::Undo),
        ))
        .child(surface::history_button(
            message("Redo"),
            true,
            history.1,
            move || redo.edit(Edit::Redo),
        ))
}

#[derive(Clone, Copy)]
pub(super) enum Parameter {
    Gain,
    Pan,
    Send,
}
pub(super) fn preview(s: Rc<Session>, id: &str, param: Parameter) -> impl Fn(f64) + use<> {
    let (kind, handle, token, min, range) = match param {
        Parameter::Gain => (
            ParameterTargetKind::MixerChannel,
            EmbeddedAudioHost::mixer_channel_handle(id),
            CHANNEL_GAIN_FULL_RANGE_TOKEN,
            -90.,
            102.,
        ),
        Parameter::Pan => (
            ParameterTargetKind::MixerChannel,
            EmbeddedAudioHost::mixer_channel_handle(id),
            1,
            -1.,
            2.,
        ),
        Parameter::Send => (
            ParameterTargetKind::MixerSend,
            EmbeddedAudioHost::mixer_send_handle(id),
            SEND_LEVEL_FULL_RANGE_TOKEN,
            -90.,
            102.,
        ),
    };
    move |value| {
        if s.deployed.get() && !s.busy.get_untracked() {
            let host = &s.audio.host;
            host.enqueue_parameter(ParameterCommand {
                session_epoch: host.session_epoch(),
                sequence: host.next_parameter_sequence(),
                target_kind: kind,
                runtime_handle: handle,
                parameter_token: token,
                target_generation: 1,
                value: ((value - min) / range).clamp(0., 1.),
                gesture: ParameterGesture::Perform,
            });
        }
    }
}
fn channel_strip(
    s: Rc<Session>,
    state: &Snapshot,
    ch: &Channel,
    layout: surface::Layout,
    selected: &str,
    insert_drag: &plugins::InsertDrag,
) -> AnyElement {
    let p = palette();
    let selector = s.selected;
    let select_id = ch.id.clone();
    let pan_id = ch.id.clone();
    let span = s.clone();
    let pan = surface::pan(
        format!("{} · {}", ch.name, message("Pan")),
        ch.pan,
        preview(s.clone(), &ch.id, Parameter::Pan),
        move |pan| {
            span.edit(Edit::Pan {
                id: pan_id.clone(),
                pan,
            })
        },
    )
    .into_element();
    let gain_id = ch.id.clone();
    let sgain = s.clone();
    let meters = s.meters;
    let handle = EmbeddedAudioHost::mixer_channel_handle(&ch.id);
    let fader = surface::fader(
        format!("{} · {}", ch.name, message("Gain dB")),
        ch.gain_db,
        preview(s.clone(), &ch.id, Parameter::Gain),
        move |gain_db| {
            sgain.edit(Edit::Gain {
                id: gain_id.clone(),
                gain_db,
            })
        },
        move || {
            meters.with(|list| {
                list.iter()
                    .find(|m| m.runtime_handle == handle)
                    .map_or((0., 0., false), |m| (m.post_left, m.post_right, m.clipped))
            })
        },
    )
    .into_element();
    let kind = match ch.kind.as_str() {
        "audio" => "Audio",
        "instrument" => "Instrument",
        "aux" => "BUS",
        "output" => "Output",
        _ => "Master",
    };
    let output = if let Some(target) = &ch.output_id {
        let width = state
            .route_formats
            .outputs
            .get(&ch.id)
            .copied()
            .unwrap_or_else(|| {
                state
                    .channels
                    .iter()
                    .any(|c| c.id == *target && c.kind == "output")
            });
        let label = route_label(state, target, width);
        let choices = route_choices(state, &ch.id, None);
        let id = ch.id.clone();
        let s = s.clone();
        surface::menu_slot(label, move || {
            let s = s.clone();
            let id = id.clone();
            choices.menu(move |target, stereo| {
                s.edit(Edit::Route(RouteOwner::Channel, id.clone(), target, stereo))
            })
        })
        .into_element()
    } else if ch.kind == "output" {
        details::hardware(s.clone(), state, ch)
    } else {
        surface::indicator(message("GLOBAL")).into_element()
    };
    let controls = input::controls(s.clone(), state, ch);
    let input = input::slot(s.clone(), state, ch);
    let color =
        state
            .mixer_settings
            .colors
            .get(&ch.id)
            .copied()
            .unwrap_or(match ch.kind.as_str() {
                "instrument" => p.midi,
                "aux" => p.pan,
                "master" => 0x9286ea,
                "output" => 0xff85ad,
                _ => 0x528dff,
            });
    let menu = details::channel(s.clone(), ch, color);
    let inserts = if ch.kind == "master" {
        surface::indicator(message("No insert")).into_element()
    } else {
        plugins::inserts(s.clone(), state, &ch.id, insert_drag)
    };
    let rename = s.clone();
    let rename_id = ch.id.clone();
    let sends = sends::slots(s, state, ch);
    surface::strip_with_name(
        surface::Strip {
            name: ch.name.clone(),
            kind: message(kind),
            background: match ch.kind.as_str() {
                "master" => p.mix_master,
                "aux" => p.mix_aux,
                _ => p.mix_section,
            },
            color,
            selected: selected == ch.id,
            input,
            inserts,
            sends,
            output,
            pan,
            fader,
            controls,
            select: Rc::new(move || selector.set(select_id.clone())),
        },
        layout,
        Some(menu),
        Rc::new(move |name| rename.edit(Edit::RenameChannel(rename_id.clone(), name))),
    )
    .into_element()
}

impl Session {
    pub(crate) fn master_preview(self: &Rc<Self>) -> impl Fn(f64) + use<> {
        preview(self.clone(), "master", Parameter::Gain)
    }
}
