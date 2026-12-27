use super::{picker::Target, *};
use crate::i18n::message;
use heron_native_ui::strip as surface;

fn empty(s: Rc<Session>, target: Target) -> AnyElement {
    let trigger = surface::empty_slot(
        message(if target.instrument {
            "Instrument"
        } else {
            "Add insert"
        }),
        false,
        || {},
    );
    surface::popup(trigger, move || {
        picker::panel(s.clone(), target.clone()).into_element()
    })
    .into_element()
}
pub(crate) fn input_slot(s: Rc<Session>, state: &Snapshot, id: &str) -> AnyElement {
    if let Some(slot) = state
        .plugins
        .iter()
        .find(|p| p.slot.channel == id && p.slot.instrument)
    {
        occupied(s, slot.clone(), state).into_element()
    } else {
        empty(
            s,
            Target {
                channel: id.into(),
                instrument: true,
                index: 0,
                replacing: None,
            },
        )
    }
}
pub(crate) fn inserts(s: Rc<Session>, state: &Snapshot, id: &str, drag: &InsertDrag) -> AnyElement {
    let slots = state
        .plugins
        .iter()
        .filter(|p| p.slot.channel == id && !p.slot.instrument)
        .collect::<Vec<_>>();
    let next = slots.last().map_or(0, |s| s.slot.slot.saturating_add(1));
    view()
        .child(
            slots
                .iter()
                .enumerate()
                .map(|(index, &p)| {
                    let row = view()
                        .flex_row()
                        .items_center()
                        .child(drag.grip(s.clone(), p.slot.id.clone(), &p.slot.name))
                        .child(view().flex_1().child(occupied(s.clone(), p.clone(), state)));
                    drag.row(
                        id,
                        Some(&p.slot.id),
                        slots.get(index + 1).map(|p| p.slot.id.as_str()),
                        row.into_element(),
                    )
                })
                .collect::<Vec<_>>(),
        )
        .child(drag.row(
            id,
            None,
            None,
            empty(
                s,
                Target {
                    channel: id.into(),
                    instrument: false,
                    index: next,
                    replacing: None,
                },
            ),
        ))
        .into_element()
}

fn occupied(s: Rc<Session>, p: StudioPlugin, state: &Snapshot) -> AnyElement {
    let palette = heron_native_ui::palette();
    let slot = p.slot.clone();
    let id = slot.id.clone();
    let sid = id.clone();
    let sopen = s.clone();
    let switch = s.clone();
    if id == heron_project_document::studio_plugins::METRONOME_SLOT {
        let name = slot.name;
        return nsh_base::button()
            .items_center()
            .justify_center()
            .h(px(28.))
            .bg(rgb(palette.face_instrument))
            .rounded(px(5.))
            .accessibility_label(name.clone())
            .on_press({
                let name = name.clone();
                move || access_slot(s.clone(), id.clone(), name.clone(), false)
            })
            .child(
                text(name)
                    .text_size(px(9.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff)),
            )
            .into_element();
    }
    let title = slot.name.clone();
    let open_name = slot.name.clone();
    let unavailable = s.unavailable_plugins;
    let err_id = id.clone();
    let sources = crate::plugin_routing::Sources::studio(state).for_channel(&slot.channel);
    let chain: Vec<_> = state
        .plugins
        .iter()
        .filter(|other| other.slot.channel == slot.channel && !other.slot.instrument)
        .map(|o| o.slot.id.clone())
        .collect();
    let index = chain.iter().position(|o| o == &id);
    let enabled = p.enabled;
    view()
        .flex_row()
        .h(px(22.))
        .items_center()
        .child(view().w(px(20.)).child(surface::state_button(
            message(if enabled { "Bypass" } else { "Enable" }),
            "⏻",
            enabled,
            palette.input,
            move || {
                switch.edit(Edit::Plugin(PluginEdit::Enable {
                    id: sid.clone(),
                    enabled: !enabled,
                }))
            },
        )))
        .child(view().flex_1().child(dynamic(move || {
            let missing = unavailable.with(|map| map.contains_key(&err_id));
            let s = sopen.clone();
            let id = err_id.clone();
            let name = open_name.clone();
            surface::slot(
                if missing {
                    format!("! {name}")
                } else {
                    name.clone()
                },
                move || access_slot(s.clone(), id.clone(), name.clone(), missing),
            )
        })))
        .child(
            view()
                .w(px(18.))
                .child(surface::menu_slot("⌄".into(), move || {
                    let delete = s.clone();
                    let remove_id = id.clone();
                    let mut menu = view().gap_1().child(text(title.clone()).text_xs());
                    if let Some(reason) = unavailable.with_untracked(|m| m.get(&id).cloned()) {
                        menu = menu.child(text(reason).text_xs())
                    }
                    let replace = s.clone();
                    let target = Target {
                        channel: slot.channel.clone(),
                        index: slot.slot,
                        instrument: slot.instrument,
                        replacing: Some(id.clone()),
                    };
                    menu = menu.child(surface::menu_slot(message("Replace plug-in"), move || {
                        picker::panel(replace.clone(), target.clone()).into_element()
                    }));
                    for (label, other) in [
                        (
                            "Move up",
                            index
                                .and_then(|i| i.checked_sub(1))
                                .and_then(|i| chain.get(i)),
                        ),
                        ("Move down", index.and_then(|i| chain.get(i + 1))),
                    ] {
                        if let Some(other) = other {
                            let s = s.clone();
                            let a = id.clone();
                            let b = other.clone();
                            menu = menu.child(surface::menu_action(message(label), move || {
                                s.edit(Edit::Plugin(PluginEdit::Swap {
                                    id: a.clone(),
                                    other: b.clone(),
                                }))
                            }))
                        }
                    }
                    let route = s.clone();
                    let route_id = id.clone();
                    menu.child(crate::plugin_routing::panel(
                        s.tasks,
                        crate::plugin_routing::Slot {
                            locator: slot.locator.clone(),
                            builtin: slot.builtin.clone(),
                            instrument: slot.instrument,
                            audio: slot.audio.clone(),
                        },
                        sources.clone(),
                        move |audio| {
                            route.edit(Edit::Plugin(PluginEdit::Audio {
                                id: route_id.clone(),
                                audio,
                            }))
                        },
                    ))
                    .child(surface::menu_action(message("Remove"), move || {
                        delete.edit(Edit::Plugin(PluginEdit::Remove(remove_id.clone())))
                    }))
                    .into_element()
                })),
        )
        .into_element()
}
