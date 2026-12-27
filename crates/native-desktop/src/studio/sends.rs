use super::{Edit, Session, Snapshot, mixer};
use crate::i18n::message;
use heron_dsp_runtime::protocol::LiveMixerSendTap;
use heron_native_ui::{palette, strip as surface};
use heron_project_document::{Channel, RouteOwner, SendSettings, StudioSend};
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) fn slots(s: Rc<Session>, state: &Snapshot, ch: &Channel) -> AnyElement {
    if !matches!(ch.kind.as_str(), "audio" | "instrument" | "aux") {
        return surface::indicator(message("No send")).into_element();
    }
    let rows = state
        .sends
        .iter()
        .filter(|item| item.source == ch.id)
        .map(|item| occupied(s.clone(), state, item))
        .collect::<Vec<_>>();
    let choices = mixer::route_choices(state, &ch.id, Some(""));
    let source = ch.id.clone();
    view()
        .gap(px(2.))
        .child(rows)
        .child(surface::popup(
            surface::empty_slot(
                format!("{} · {}", message("Add send"), ch.name),
                true,
                || {},
            ),
            move || {
                let s = s.clone();
                let source = source.clone();
                choices.menu(move |target, stereo| {
                    s.edit(Edit::AddRoutedSend(
                        StudioSend {
                            id: s.next_operation(),
                            source: source.clone(),
                            target,
                            settings: SendSettings {
                                enabled: true,
                                level_db: -90.,
                                tap: LiveMixerSendTap::PostPan,
                            },
                        },
                        stereo,
                    ))
                })
            },
        ))
        .into_element()
}
fn occupied(s: Rc<Session>, state: &Snapshot, send: &StudioSend) -> AnyElement {
    let p = palette();
    let tap = send.settings.tap;
    let width = state
        .route_formats
        .sends
        .get(&send.id)
        .copied()
        .unwrap_or_else(|| {
            state
                .channels
                .iter()
                .any(|c| c.id == send.target && c.kind == "output")
        });
    let label = mixer::route_label(state, &send.target, width);
    let choices = mixer::route_choices(state, &send.source, Some(&send.id));
    let color = if !send.settings.enabled {
        p.faint
    } else if tap == LiveMixerSendTap::PostPan {
        p.meter
    } else {
        p.pan
    };
    let edit = s.clone();
    let id = send.id.clone();
    let settings = send.settings.clone();
    let current = signal(settings.level_db);
    let live = mixer::preview(s.clone(), &id, mixer::Parameter::Send);
    let knob = surface::send_level(
        format!("{label} · {}", message("Send level")),
        settings.level_db,
        color,
        move |v| {
            current.set(v);
            live(v)
        },
        move |v| {
            let mut next = settings.clone();
            next.level_db = v;
            edit.edit(Edit::SetSend(id.clone(), Some(next)))
        },
    )
    .into_element();
    let knob = view()
        .pointer_events(if send.settings.enabled {
            nsh_core::PointerEvents::Auto
        } else {
            nsh_core::PointerEvents::None
        })
        .child(knob)
        .into_element();
    let details = send.clone();
    let slot = surface::menu_slot(label.clone(), move || {
        let id = details.id.clone();
        let name = label.clone();
        let mut menu = view()
            .gap_1()
            .child(text(move || format!("{} · {:+.1} dB", name, current.get())).text_xs());
        let change = s.clone();
        let rt = id.clone();
        // The format and destination constitute a single document edit.
        let choices = choices.clone();
        menu = menu.child(surface::menu_slot(message("Destination"), move || {
            let s = change.clone();
            let id = rt.clone();
            choices.menu(move |target, stereo| {
                s.edit(Edit::Route(RouteOwner::Send, id.clone(), target, stereo))
            })
        }));
        for (target, title) in [
            (LiveMixerSendTap::Pre, "Pre-fader"),
            (LiveMixerSendTap::Post, "Post-fader"),
            (LiveMixerSendTap::PostPan, "Post-pan"),
        ] {
            let edit = s.clone();
            let id = id.clone();
            let mut updated = details.settings.clone();
            updated.tap = target;
            let label = if target == tap {
                format!("✓ {}", message(title))
            } else {
                message(title)
            };
            menu = menu.child(surface::menu_action(label, move || {
                edit.edit(Edit::SetSend(id.clone(), Some(updated.clone())))
            }))
        }
        let enable = s.clone();
        let enabled_id = id.clone();
        let mut settings = details.settings.clone();
        settings.enabled = !settings.enabled;
        let remove = s.clone();
        menu.child(surface::menu_action(
            message(if details.settings.enabled {
                "Bypass"
            } else {
                "Enable"
            }),
            move || enable.edit(Edit::SetSend(enabled_id.clone(), Some(settings.clone()))),
        ))
        .child(surface::menu_action(message("Remove send"), move || {
            remove.edit(Edit::SetSend(id.clone(), None))
        }))
        .into_element()
    });
    let destination = view().flex_1().child(slot);
    let mut row = view()
        .flex_row()
        .h(px(22.))
        .items_center()
        .border_l_1()
        .border_color(rgb(color))
        .opacity(if send.settings.enabled { 1. } else { 0.62 });
    row = if tap == LiveMixerSendTap::Pre {
        row.child(knob).child(destination)
    } else {
        row.child(destination).child(knob)
    };
    row.into_element()
}
