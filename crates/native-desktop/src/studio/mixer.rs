use super::{Edit, Session, action};
use heron_audio_host::runtime::embedded::EmbeddedAudioHost;
use heron_dsp_runtime::protocol::{ParameterCommand, ParameterGesture, ParameterTargetKind};
use heron_project_document::Channel;
use nsh_base::{SliderValue, slider};
use nsh_core::prelude::*;
use std::rc::Rc;

pub fn add_controls(session: Rc<Session>) -> impl IntoElement {
    view()
        .flex_row()
        .gap_2()
        .items_center()
        .child(crate::i18n::caption("Mixer").text_lg())
        .child(
            [
                ("audio", "Audio", "Add audio"),
                ("instrument", "Instrument", "Add instrument"),
                ("aux", "Aux", "Add aux"),
            ]
            .into_iter()
            .map(|(kind, label, add)| {
                let session = session.clone();
                action(add, move || {
                    let index = session.state.get_untracked().map_or(1, |state| {
                        state.channels.iter().filter(|c| c.kind == kind).count() + 1
                    });
                    session.edit(Edit::AddChannel {
                        id: format!("{kind}-{}", session.next_operation()),
                        name: format!("{} {index}", crate::i18n::message(label)),
                        kind: kind.into(),
                    });
                })
            })
            .collect::<Vec<_>>(),
        )
}

#[derive(Clone, Copy)]
enum Parameter {
    Gain,
    Pan,
}

fn parameter(channel: &Channel, session: Rc<Session>, parameter: Parameter) -> impl IntoElement {
    let id = channel.id.clone();
    let handle = EmbeddedAudioHost::mixer_channel_handle(&id);
    let (initial, min, max, step, token) = match parameter {
        Parameter::Gain => (
            channel.gain_db,
            -90.,
            12.,
            0.5,
            heron_dsp_runtime::protocol::CHANNEL_GAIN_FULL_RANGE_TOKEN,
        ),
        Parameter::Pan => (channel.pan, -1., 1., 0.1, 1),
    };
    let preview = session.clone();
    let current = signal(initial);
    view()
        .flex_row()
        .gap_2()
        .items_center()
        .child(
            slider()
                .w(px(105.))
                .min(min)
                .max(max)
                .step(step)
                .value(move || Some(SliderValue::Single(current.get())))
                .track_class("h-2 rounded bg-slate-700")
                .thumb_class("size-4 rounded bg-white")
                .on_change(move |value: &SliderValue| {
                    if let SliderValue::Single(n) = value {
                        current.set(*n);
                        if preview.deployed.get() && !preview.busy.get_untracked() {
                            let host = &preview.audio.host;
                            host.enqueue_parameter(ParameterCommand {
                                session_epoch: host.session_epoch(),
                                sequence: host.next_parameter_sequence(),
                                target_kind: ParameterTargetKind::MixerChannel,
                                runtime_handle: handle,
                                parameter_token: token,
                                target_generation: 1,
                                value: ((*n - min) / (max - min)).clamp(0., 1.),
                                gesture: ParameterGesture::Perform,
                            });
                        }
                    }
                })
                .on_change_end(move |value: &SliderValue| {
                    if let SliderValue::Single(n) = value
                        && *n != initial
                    {
                        session.edit(match parameter {
                            Parameter::Gain => Edit::Gain {
                                id: id.clone(),
                                gain_db: *n,
                            },
                            Parameter::Pan => Edit::Pan {
                                id: id.clone(),
                                pan: *n,
                            },
                        });
                    }
                }),
        )
        .child(text(move || format!("{:+.1}", current.get())).w(px(45.0)))
}

fn meter(id: &str, session: &Session) -> impl IntoElement {
    let handle = EmbeddedAudioHost::mixer_channel_handle(id);
    let meters = session.meters;
    dynamic(move || {
        let (left, right, clipped) = meters.with(|all| {
            all.iter()
                .find(|m| m.runtime_handle == handle)
                .map_or((0., 0., false), |m| (m.post_left, m.post_right, m.clipped))
        });
        let width = 90.;
        let mut paint = Painter::new()
            .fill_color(rgb(0x344354))
            .fill_rect(0., 0., width, 12.);
        for (row, level) in [left, right].into_iter().enumerate() {
            let db = 20. * level.log10();
            let fraction = (1. + db / 60.).clamp(0., 1.);
            paint = paint
                .fill_color(rgb(if clipped { 0xf17c65 } else { 0x6ad5bd }))
                .fill_rect(0., row as f32 * 7., fraction * width, 5.);
        }
        let peak = left.max(right);
        let label = if peak > 0. {
            format!("{:.0} dBFS", 20. * peak.log10())
        } else {
            "−∞ dBFS".into()
        };
        view()
            .flex_row()
            .gap_2()
            .items_center()
            .child(canvas(paint).w(px(width)).h(px(12.)))
            .child(text(label))
    })
}

pub fn strip(channel: Channel, session: Rc<Session>) -> impl IntoElement {
    let sends = super::sends::panel(session.clone(), &channel);
    let select = session.selected;
    let select_id = channel.id.clone();
    let mute = session.clone();
    let mute_id = channel.id.clone();
    let solo = session.clone();
    let solo_id = channel.id.clone();
    let routing = signal(false);
    let targets = session
        .state
        .get_untracked()
        .map(|s| s.channels)
        .unwrap_or_default();
    let routing_id = channel.id.clone();
    let routing_kind = channel.kind.clone();
    let router = session.clone();
    let destinations = move || {
        if !routing.get() {
            return None;
        }
        let session = router.clone();
        let mut dest = Vec::new();
        for target in targets.clone() {
            if target.id == routing_id
                || matches!(routing_kind.as_str(), "master" | "output")
                || !matches!(target.kind.as_str(), "aux" | "output")
            {
                continue;
            }
            let session = session.clone();
            let id = routing_id.clone();
            dest.push(
                action(target.name, move || {
                    session.edit(Edit::Output {
                        id: id.clone(),
                        target: target.id.clone(),
                    })
                })
                .into_element(),
            );
        }
        Some(view().flex_row().gap_2().child(dest))
    };
    let output = channel.output_id.as_ref().and_then(|id| {
        session
            .state
            .get_untracked()?
            .channels
            .into_iter()
            .find(|ch| ch.id == *id)
            .map(|ch| ch.name)
    });
    view()
        .gap_2()
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(when(
                    {
                        let kind = channel.kind.clone();
                        move || matches!(kind.as_str(), "audio" | "instrument")
                    },
                    {
                        let name = channel.name.clone();
                        move || {
                            let id = select_id.clone();
                            let name = name.clone();
                            dynamic(move || {
                                let id = id.clone();
                                let label = if id == select.get() {
                                    format!("✓ {name}")
                                } else {
                                    name.clone()
                                };
                                action(label, move || select.set(id.clone()))
                            })
                        }
                    },
                ))
                .child(
                    (!matches!(channel.kind.as_str(), "audio" | "instrument"))
                        .then(|| text(channel.name.clone())),
                )
                .child(crate::i18n::caption("Gain dB"))
                .child(parameter(&channel, session.clone(), Parameter::Gain))
                .child(crate::i18n::caption("Pan"))
                .child(parameter(&channel, session.clone(), Parameter::Pan))
                .child(meter(&channel.id, &session))
                .child(action(
                    if channel.muted { "Unmute" } else { "Mute" },
                    move || {
                        mute.edit(Edit::Muted {
                            id: mute_id.clone(),
                            enabled: !channel.muted,
                        })
                    },
                ))
                .child(action(
                    if channel.soloed { "Unsolo" } else { "Solo" },
                    move || {
                        solo.edit(Edit::Soloed {
                            id: solo_id.clone(),
                            enabled: !channel.soloed,
                        })
                    },
                ))
                .child(output.map(|out| {
                    action(
                        crate::i18n::message("To {output}").replace("{output}", &out),
                        move || routing.set(!routing.get_untracked()),
                    )
                })),
        )
        .child(dynamic(destinations))
        .child(sends)
}
