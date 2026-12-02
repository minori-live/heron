use super::*;
use crate::{app::action, plugin_instance::Choice};
use heron_project_document::studio_plugins::PluginSlot;

fn add(session: &Rc<Session>, choice: Choice) {
    let Some(state) = session.state.get_untracked() else {
        return;
    };
    let channel = session.selected.get_untracked();
    let Some(ch) = state.channels.iter().find(|c| c.id == channel) else {
        return;
    };
    let Choice {
        name,
        instrument,
        locator,
        builtin,
        ara_factory_class_id,
        audio,
    } = choice;
    if instrument && ch.kind != "instrument" {
        session
            .status
            .set(crate::i18n::message("Select an instrument channel first"));
        return;
    }
    let slot = if instrument {
        0
    } else {
        state
            .plugins
            .iter()
            .filter(|p| p.slot.channel == channel && !p.slot.instrument)
            .map(|p| p.slot.slot)
            .max()
            .map_or(0, |n| n.saturating_add(1))
    };
    session.edit(Edit::Plugin(PluginEdit::Add(PluginSlot {
        id: session.next_operation(),
        name,
        channel,
        slot,
        instrument,
        locator,
        builtin,
        ara_factory_class_id,
        audio,
    })));
}

pub(super) fn picker(s: Rc<Session>) -> impl IntoElement {
    let options = signal(Vec::<Choice>::new());
    let mut row = view()
        .flex_row()
        .gap_2()
        .child(crate::i18n::caption("Plug-in rack").text_lg());
    for (label, bundled) in [("Add bundled plug-in", true), ("Browse plug-in", false)] {
        let s = s.clone();
        row = row.child(action(label, move || {
            if s.busy.get_untracked() {
                return;
            }
            let s = s.clone();
            s.busy.set(true);
            s.tasks.spawn(async move {
                let result = if bundled {
                    plugin_instance::bundled().await.map(Some)
                } else {
                    plugin_instance::choices().await
                };
                match result {
                    Ok(Some(choices)) => options.set(choices),
                    Ok(None) => {}
                    Err(err) => s.status.set(err),
                }
                s.busy.set(false);
            });
        }));
    }
    view().gap_2().child(row).child(dynamic(move || {
        let mut choices = Vec::new();
        for choice in options.get() {
            let s = s.clone();
            choices.push(
                action(choice.name.clone(), move || {
                    options.set(Vec::new());
                    add(&s, choice.clone())
                })
                .into_element(),
            )
        }
        if !choices.is_empty() {
            choices.push(
                action("Cancel plug-in selection", move || options.set(Vec::new())).into_element(),
            )
        }
        view().flex_row().gap_2().child(choices)
    }))
}
