use super::*;
use heron_project_document::StripSetting;

pub(super) fn channel(s: Rc<Session>, ch: &Channel, color: u32) -> AnyElement {
    let id = ch.id.clone();
    let name = ch.name.clone();
    let deletable = ch.kind != "master" && ch.id != "metronome";
    view()
        .w(px(19.))
        .child(surface::channel_menu(name.clone(), move || {
            let edit = s.clone();
            let channel = id.clone();
            let mut menu = view().gap(px(8.)).child(surface::channel_color(
                format!("{} · {}", name, message("Color")),
                color,
                move |rgb| {
                    edit.edit(Edit::StripSetting(
                        channel.clone(),
                        StripSetting::Color(rgb),
                    ));
                },
            ));
            if deletable {
                let s = s.clone();
                let id = id.clone();
                menu = menu.child(surface::menu_slot(message("Delete channel"), move || {
                    let s = s.clone();
                    let id = id.clone();
                    surface::menu_action(message("Confirm delete channel"), move || {
                        s.edit(Edit::RemoveChannel(id.clone()))
                    })
                    .into_element()
                }));
            }
            menu.into_element()
        }))
        .into_element()
}
pub(super) fn hardware(s: Rc<Session>, state: &Snapshot, ch: &Channel) -> AnyElement {
    let id = ch.id.clone();
    let first = state.mixer_settings.hardware.get(&id).copied().unwrap_or(1);
    let occupied = state
        .channels
        .iter()
        .filter(|c| c.id != id && c.kind == "output")
        .map(|c| {
            state
                .mixer_settings
                .hardware
                .get(&c.id)
                .copied()
                .unwrap_or(1)
        })
        .collect::<Vec<_>>();
    let name = |first: u16| format!("HW {first}–{}", first + 1);
    let target = s.clone();
    let target_id = id.clone();
    let current = s.rack.latency_output.borrow();
    let active = s.low_latency.get()
        && (if current.is_empty() {
            id == "output-1-2"
        } else {
            id == *current
        });
    drop(current);
    let routing = surface::menu_slot(name(first), move || {
        let mut menu = view()
            .gap_1()
            .child(text(message("Hardware output")).text_xs());
        for first in (1u16..32)
            .step_by(2)
            .filter(|lane| !occupied.contains(lane))
        {
            let s = s.clone();
            let id = id.clone();
            menu = menu.child(surface::menu_action(name(first), move || {
                s.edit(Edit::StripSetting(
                    id.clone(),
                    StripSetting::Hardware(first),
                ))
            }))
        }
        let bounce = s.panels.export;
        let select = s.selected;
        let output = id.clone();
        menu.child(surface::menu_action(message("Bounce output"), move || {
            select.set(output.clone());
            bounce.set(true)
        }))
        .into_element()
    });
    view()
        .flex_row()
        .items_center()
        .child(view().flex_1().child(routing))
        .child(surface::state_button(
            message("Low latency output"),
            "ϟ",
            active,
            palette().meter,
            move || {
                if target.busy.get_untracked() {
                    return;
                }
                let Some(doc) = target.document.borrow().clone() else {
                    return;
                };
                let Some(state) = target.state.get_untracked() else {
                    return;
                };
                let previous = target.rack.latency_output.replace(target_id.clone());
                let s = target.clone();
                s.busy.set(true);
                s.tasks.spawn(async move {
                    if s.rack.low_latency.get()
                        && s.deployed.get()
                        && let Err(e) = s.deploy(&doc, &state).await
                    {
                        s.rack.latency_output.replace(previous);
                        s.status.set(e)
                    }
                    s.busy.set(false)
                });
            },
        ))
        .into_element()
}
