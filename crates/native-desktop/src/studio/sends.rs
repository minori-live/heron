use super::{Edit, Session, Snapshot, mixer};
use crate::i18n::message;
use heron_dsp_runtime::protocol::LiveMixerSendTap;
use heron_native_ui::{motion, palette, strip as surface};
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
        .gap(px(1.))
        .child(rows)
        .child(surface::popup(
            surface::empty_slot(format!("{} · {}", message("Add send"), ch.name), true),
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
        p.action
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
    let positions = [
        (LiveMixerSendTap::Pre, message("Pre-fader")),
        (LiveMixerSendTap::Post, message("Post-fader")),
        (LiveMixerSendTap::PostPan, message("Post-pan")),
    ];
    let position = positions
        .iter()
        .find(|(t, _)| *t == tap)
        .map_or("", |(_, label)| label.as_str());
    let description = format!("{label} · {position}");
    let trigger = surface::send_target(label.clone()).tooltip(heron_native_ui::feedback::tip(
        text(move || format!("{description} · {:+.1} dB", current.get())),
    ));
    let details = send.clone();
    let slot = surface::popup(trigger, move || {
        let id = details.id.clone();
        let remove = s.clone();
        let remove_id = id.clone();
        let enable = s.clone();
        let enabled_id = id.clone();
        let mut settings = details.settings.clone();
        let enabled = settings.enabled;
        settings.enabled = !enabled;
        let header = view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        text(message("Send").to_uppercase())
                            .text_size(px(10.))
                            .text_color(rgb(p.accent)),
                    )
                    .child(
                        text(label.clone())
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD),
                    ),
            )
            .child(
                nsh_base::menu_item()
                    .w(px(25.))
                    .h(px(25.))
                    .rounded(px(4.))
                    .justify_center()
                    .items_center()
                    .destructive(true)
                    .accessibility_label(message("Remove send"))
                    .style_with(motion::fast)
                    .bg(rgba((p.record << 8) | 36))
                    .hover(move |s| s.bg(rgba((p.record << 8) | 66)))
                    .app_class("focus-visible:outline-2")
                    .cursor_pointer()
                    .on_select(move || remove.edit(Edit::SetSend(remove_id.clone(), None)))
                    .child(surface::trash_icon(p.record, 12.)),
            );
        let toggle = view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                text(message("Enabled"))
                    .text_size(px(11.))
                    .text_color(rgb(p.subtle)),
            )
            .child(option(
                message(if enabled { "On" } else { "Off" }),
                enabled,
                move || enable.edit(Edit::SetSend(enabled_id.clone(), Some(settings.clone()))),
            ));
        let change = s.clone();
        let rt = id.clone();
        // The format and destination constitute a single document edit.
        let choices = choices.clone();
        let destination =
            surface::menu_button(message("Destination"), label.clone(), None, move || {
                let s = change.clone();
                let id = rt.clone();
                choices.menu(move |target, stereo| {
                    s.edit(Edit::Route(RouteOwner::Send, id.clone(), target, stereo))
                })
            });
        let mut taps = view().flex_row().gap(px(4.));
        for (target, title) in &positions {
            let edit = s.clone();
            let id = id.clone();
            let mut updated = details.settings.clone();
            updated.tap = *target;
            taps = taps.child(view().flex_1().child(option(
                title.clone(),
                *target == tap,
                move || edit.edit(Edit::SetSend(id.clone(), Some(updated.clone()))),
            )));
        }
        view()
            .gap(px(10.))
            .p(px(10.))
            .child(header)
            .child(toggle)
            .child(
                view()
                    .gap(px(5.))
                    .child(
                        text(message("Destination"))
                            .text_size(px(11.))
                            .text_color(rgb(p.subtle)),
                    )
                    .child(destination),
            )
            .child(taps)
            .into_element()
    });
    surface::send_row(
        tap == LiveMixerSendTap::Pre,
        send.settings.enabled,
        knob,
        slot,
    )
    .into_element()
}

fn option(label: String, selected: bool, action: impl Fn() + 'static) -> impl IntoElement {
    let p = palette();
    nsh_base::menu_item()
        .h(px(25.))
        .min_w(px(42.))
        .px(px(4.))
        .rounded(px(4.))
        .items_center()
        .justify_center()
        .accessibility_label(label.clone())
        .checked(Some(selected))
        .bg(rgb(if selected { p.action } else { p.raised }))
        .style_with(motion::fast)
        .hover(|s| s.brightness(1.1))
        .app_class("focus-visible:outline-2")
        .cursor_pointer()
        .on_select(action)
        .child(text(label).text_size(px(10.)).text_color(rgb(if selected {
            p.canvas
        } else {
            p.text
        })))
}
