use super::{Edit, Session, action};
use heron_dsp_runtime::protocol::LiveMixerSendTap;
use heron_project_document::{Channel, SendSettings, StudioSend};
use nsh_base::{SliderValue, slider};
use nsh_core::prelude::*;
use std::rc::Rc;

pub fn panel(session: Rc<Session>, channel: &Channel) -> impl IntoElement {
    let mut row = view().gap_2();
    if !matches!(channel.kind.as_str(), "audio" | "instrument" | "aux") {
        return row;
    }
    let Some(state) = session.state.get_untracked() else {
        return row;
    };
    let opened = signal(false);
    let source = channel.id.clone();
    let picker = session.clone();
    let targets: Vec<_> = state
        .channels
        .iter()
        .filter(|c| c.id != source && matches!(c.kind.as_str(), "aux" | "output"))
        .cloned()
        .collect();
    row = row.child(
        view()
            .flex_row()
            .gap_2()
            .child(action("Add send", move || {
                opened.set(!opened.get_untracked())
            }))
            .child(dynamic(move || {
                if !opened.get() {
                    return None;
                }
                Some(
                    view().flex_row().gap_2().child(
                        targets
                            .iter()
                            .map(|c| {
                                let session = picker.clone();
                                let target = c.id.clone();
                                let source = source.clone();
                                action(c.name.clone(), move || {
                                    session.edit(Edit::AddSend(StudioSend {
                                        id: session.next_operation(),
                                        source: source.clone(),
                                        target: target.clone(),
                                        settings: SendSettings {
                                            enabled: true,
                                            level_db: -12.,
                                            tap: LiveMixerSendTap::PostPan,
                                        },
                                    }))
                                })
                            })
                            .collect::<Vec<_>>(),
                    ),
                )
            })),
    );
    for send in state.sends.iter().filter(|s| s.source == channel.id) {
        let target = state
            .channels
            .iter()
            .find(|c| c.id == send.target)
            .map_or(send.target.as_str(), |c| c.name.as_str());
        let settings = send.settings.clone();
        let current = signal(settings.level_db);
        let update = |change: fn(&mut SendSettings)| {
            let session = session.clone();
            let id = send.id.clone();
            let settings = settings.clone();
            move || {
                let mut next = settings.clone();
                change(&mut next);
                session.edit(Edit::SetSend(id.clone(), Some(next)))
            }
        };
        let level = session.clone();
        let level_id = send.id.clone();
        let remove = session.clone();
        let remove_id = send.id.clone();
        row = row.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text(
                    crate::i18n::message("Send · {target}").replace("{target}", target),
                ))
                .child(action(
                    if settings.enabled { "Bypass" } else { "Enable" },
                    update(|s| s.enabled = !s.enabled),
                ))
                .child(action(
                    match settings.tap {
                        LiveMixerSendTap::Pre => "Pre-fader",
                        LiveMixerSendTap::Post => "Post-fader",
                        LiveMixerSendTap::PostPan => "Post-pan",
                    },
                    update(|s| {
                        s.tap = match s.tap {
                            LiveMixerSendTap::Pre => LiveMixerSendTap::Post,
                            LiveMixerSendTap::Post => LiveMixerSendTap::PostPan,
                            LiveMixerSendTap::PostPan => LiveMixerSendTap::Pre,
                        }
                    }),
                ))
                .child(
                    slider()
                        .w(px(105.))
                        .min(-90.)
                        .max(12.)
                        .step(0.5)
                        .value(move || Some(SliderValue::Single(current.get())))
                        .track_class("h-2 rounded bg-slate-700")
                        .thumb_class("size-4 rounded bg-white")
                        .on_change(move |v: &SliderValue| {
                            if let SliderValue::Single(n) = v {
                                current.set(*n)
                            }
                        })
                        .on_change_end(move |v: &SliderValue| {
                            if let SliderValue::Single(n) = v {
                                let mut next = settings.clone();
                                next.level_db = *n;
                                level.edit(Edit::SetSend(level_id.clone(), Some(next)));
                            }
                        }),
                )
                .child(text(move || format!("{:+.1} dB", current.get())))
                .child(action("Remove send", move || {
                    remove.edit(Edit::SetSend(remove_id.clone(), None))
                })),
        );
    }
    row
}
