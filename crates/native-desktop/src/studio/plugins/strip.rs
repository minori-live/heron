use super::{picker::Target, *};
use crate::i18n::message;
use heron_native_ui::strip as surface;

fn empty(s: Rc<Session>, target: Target) -> AnyElement {
    let trigger = if target.instrument {
        surface::empty_instrument(message("Choose instrument")).into_element()
    } else {
        surface::empty_slot(message("Add audio effect"), false).into_element()
    };
    surface::picker_popup(trigger, move || {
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
        occupied(s, slot, state, &[], None)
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
    let mut slots = state
        .plugins
        .iter()
        .filter(|p| p.slot.channel == id && !p.slot.instrument)
        .collect::<Vec<_>>();
    slots.sort_by_key(|p| p.slot.slot);
    let next = slots.last().map_or(0, |s| s.slot.slot.saturating_add(1));
    view()
        .child(
            slots
                .iter()
                .enumerate()
                .map(|(index, &p)| {
                    drag.row(
                        id,
                        Some(&p.slot.id),
                        slots.get(index + 1).map(|p| p.slot.id.as_str()),
                        occupied(s.clone(), p, state, &slots, Some(drag.clone())),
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

fn occupied(
    s: Rc<Session>,
    p: &StudioPlugin,
    state: &Snapshot,
    chain: &[&StudioPlugin],
    drag: Option<InsertDrag>,
) -> AnyElement {
    let slot = &p.slot;
    let id = slot.id.clone();
    let name = slot.name.clone();
    let instrument = slot.instrument;
    let enabled = p.enabled;
    let badge = crate::plugin_routing::badge(slot.audio.mode);
    let protected = id == heron_project_document::studio_plugins::METRONOME_SLOT;
    let options = (!protected).then(|| slot_options(s.clone(), slot.clone(), state, chain));
    let unavailable = s.unavailable_plugins;
    dynamic(move || {
        let missing = unavailable.with(|map| map.contains_key(&id));
        let open = s.clone();
        let key = id.clone();
        surface::insert(
            surface::Insert {
                name: name.clone(),
                instrument,
                badge,
                enabled,
                missing,
                grip: drag.as_ref().map(|d| d.grip(s.clone(), id.clone(), &name)),
                toggle: if instrument || protected {
                    None
                } else {
                    let switch = s.clone();
                    let key = id.clone();
                    Some(Rc::new(move || {
                        switch.edit(Edit::Plugin(PluginEdit::Enable {
                            id: key.clone(),
                            enabled: !enabled,
                        }))
                    }))
                },
                remove: if protected {
                    None
                } else {
                    let remove = s.clone();
                    let key = id.clone();
                    Some(Rc::new(move || {
                        remove.edit(Edit::Plugin(PluginEdit::Remove(key.clone())))
                    }))
                },
                options: options.clone(),
            },
            move || access_slot(open.clone(), key.clone()),
        )
    })
    .into_element()
}

fn slot_options(
    session: Rc<Session>,
    slot: PluginSlot,
    state: &Snapshot,
    chain: &[&StudioPlugin],
) -> Rc<dyn Fn() -> AnyElement> {
    let sources = crate::plugin_routing::Sources::studio(state).for_channel(&slot.channel);
    let index = chain.iter().position(|p| p.slot.id == slot.id);
    let up = index
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| chain.get(i))
        .map(|p| p.slot.id.clone());
    let down = index
        .and_then(|i| chain.get(i + 1))
        .map(|p| p.slot.id.clone());
    Rc::new(move || {
        let replace = session.clone();
        let target = Target {
            channel: slot.channel.clone(),
            index: slot.slot,
            instrument: slot.instrument,
            replacing: Some(slot.id.clone()),
        };
        let label = message("Replace plug-in");
        let trigger = view()
            .accessible(true)
            .focusable(true)
            .role(AccessibilityRole::Button)
            .cursor_pointer()
            .w_full()
            .min_h(px(28.))
            .px(px(10.))
            .rounded(px(4.))
            .flex_row()
            .items_center()
            .justify_between()
            .label(label.clone())
            .style_with(heron_native_ui::motion::fast)
            .hover(|s| s.bg(rgb(heron_native_ui::palette().hover)))
            .app_class("focus-visible:outline-2")
            .child(text(label).text_size(px(12.)))
            .child(text("›").text_size(px(15.)));
        let mut menu = view().gap_1().child(text(slot.name.clone()).text_xs());
        if let Some(reason) = session
            .unavailable_plugins
            .with_untracked(|m| m.get(&slot.id).cloned())
        {
            menu = menu.child(text(reason).text_xs())
        }
        let open = session.clone();
        let key = slot.id.clone();
        menu = menu.child(surface::menu_action(
            message("Open plug-in editor"),
            move || {
                access_slot(open.clone(), key.clone());
            },
        ));
        menu = menu.child(surface::picker_popup(trigger, move || {
            picker::panel(replace.clone(), target.clone()).into_element()
        }));
        for (label, other) in [("Move up", &up), ("Move down", &down)] {
            if let Some(other) = other {
                let s = session.clone();
                let a = slot.id.clone();
                let b = other.clone();
                menu = menu.child(surface::menu_action(message(label), move || {
                    s.edit(Edit::Plugin(PluginEdit::Swap {
                        id: a.clone(),
                        other: b.clone(),
                    }))
                }))
            }
        }
        let route = session.clone();
        let route_id = slot.id.clone();
        menu.child(crate::plugin_routing::panel(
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
        .into_element()
    })
}
