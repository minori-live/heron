use super::*;
use nsh_base::{SelectItem, button, select};
fn control(
    label: &'static str,
    title: &'static str,
    active: impl Fn() -> bool + 'static,
    callback: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    button()
        .h(px(23.))
        .px(px(8.))
        .rounded(px(4.))
        .items_center()
        .justify_center()
        .accessibility_label(message(title))
        .bg(move || rgb(if active() { p.raised } else { p.surface }))
        .on_press(callback)
        .child(
            caption(label)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(9.))
                .text_color(rgb(p.subtle)),
        )
}
pub(super) fn toolbar(s: Rc<Session>) -> impl IntoElement {
    let p = palette();
    let r = s.roll;
    let choices = s.clone();
    let dock = s.panels.dock;
    let picker = select()
        .items(
            SNAPS
                .iter()
                .map(|(name, _)| SelectItem::new(*name, *name))
                .collect::<Vec<_>>(),
        )
        .value(move || Some(SharedString::from(SNAPS[r.snap.get()].0)))
        .accessibility_label(message("Snap resolution"))
        .trigger(
            row()
                .w(px(112.))
                .h(px(23.))
                .px(px(8.))
                .flex_row()
                .items_center()
                .rounded(px(4.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .child(
                    text(move || SNAPS[r.snap.get()].0)
                        .flex_1()
                        .text_size(px(9.))
                        .text_color(rgb(p.text)),
                )
                .child(text("⌄").text_size(px(10.)).text_color(rgb(p.muted))),
        )
        .item_class("px-2 py-1 focus:bg-neutral-500/20")
        .popup_class("rounded border bg-neutral-100 dark:bg-neutral-800")
        .on_change(move |v: &Option<SharedString>| {
            if let Some(i) = v
                .as_ref()
                .and_then(|v| SNAPS.iter().position(|(name, _)| *name == v.as_ref()))
            {
                r.snap.set(i)
            }
        });
    row()
        .h(px(40.))
        .flex_shrink_0()
        .px(px(8.))
        .flex_row()
        .items_center()
        .gap(px(6.))
        .bg(rgb(p.surface))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(
            row()
                .flex_row()
                .items_center()
                .rounded(px(5.))
                .bg(rgb(p.sunken))
                .p(px(2.))
                .child(
                    [
                        ("Select", Tool::Select),
                        ("Draw", Tool::Draw),
                        ("Erase", Tool::Erase),
                    ]
                    .map(|(name, t)| {
                        control(name, name, move || r.tool.get() == t, move || r.tool.set(t))
                    }),
                ),
        )
        .child(
            caption("Snap")
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(9.)),
        )
        .child(picker)
        .child(control(
            "−",
            "Zoom time out",
            || false,
            move || {
                r.quarter
                    .set((r.quarter.get_untracked() * 0.8).round().max(40.))
            },
        ))
        .child(control(
            "+",
            "Zoom time in",
            || false,
            move || {
                r.quarter
                    .set((r.quarter.get_untracked() * 1.25).round().min(960.))
            },
        ))
        .child(control(
            "−",
            "Zoom keys out",
            || false,
            move || {
                r.row_height
                    .set((r.row_height.get_untracked() - 2.).max(10.))
            },
        ))
        .child(control(
            "+",
            "Zoom keys in",
            || false,
            move || {
                r.row_height
                    .set((r.row_height.get_untracked() + 2.).min(32.))
            },
        ))
        .child(
            row()
                .min_w(px(0.))
                .flex_1()
                .overflow_hidden()
                .flex_row()
                .gap(px(3.))
                .child(dynamic(move || {
                    let state = choices.state.get()?;
                    let open = r.open.get();
                    let active = choices.selected_midi;
                    Some(
                        row().flex_row().gap(px(3.)).child(
                            state
                                .musical
                                .midi_clips
                                .iter()
                                .filter(|c| open.contains(&c.id))
                                .map(|c| {
                                    let name = &state.musical.clip_names[&c.id];
                                    let color = state
                                        .mixer_settings
                                        .colors
                                        .get(&c.channel_id)
                                        .copied()
                                        .unwrap_or(0x73d6a2);
                                    let id = c.id.clone();
                                    let selected = id.clone();
                                    let is_active = active.get() == selected;
                                    button()
                                        .h(px(22.))
                                        .pr(px(7.))
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(rgb(if is_active {
                                            super::super::timeline::tint(p.surface, color, 55)
                                        } else {
                                            p.border
                                        }))
                                        .bg(rgb(if is_active {
                                            super::super::timeline::tint(p.surface, color, 20)
                                        } else {
                                            p.raised
                                        }))
                                        .on_press(move || active.set(id.clone()))
                                        .child(
                                            row()
                                                .h_full()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(row().w(px(3.)).h_full().bg(rgb(color)))
                                                .child(
                                                    text(name.to_string())
                                                        .font_weight(if is_active {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .text_size(px(11.)),
                                                ),
                                        )
                                })
                                .collect::<Vec<_>>(),
                        ),
                    )
                })),
        )
        .child(control(
            "Close",
            "Close Piano Roll",
            || false,
            move || {
                r.selected.set(BTreeSet::new());
                r.open.set(BTreeSet::new());
                s.selected_midi.set(String::new());
                s.piano_focus.set(false);
                dock.set(None);
            },
        ))
}
