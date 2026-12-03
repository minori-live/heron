use super::*;
use nsh_core::element::input;
pub(super) fn inspector(
    s: Rc<Session>,
    state: &Snapshot,
    c: Option<&LiveMidiClip>,
) -> impl IntoElement + use<> {
    let r = s.roll;
    let selected = r.selected.get();
    let p = palette();
    let items = model::visible(state, &r.open.get(), c.map_or("", |c| c.id.as_str()))
        .into_iter()
        .filter(|i| selected.contains(&i.key()))
        .collect::<Vec<_>>();
    let mut column = row()
        .w_full()
        .py(px(8.))
        .px(px(12.))
        .gap(px(5.))
        .bg(rgb(p.surface))
        .child(
            text(format!(
                "{} {}",
                items.len(),
                message(if items.len() == 1 { "note" } else { "notes" })
            ))
            .font_family("Cascadia Mono")
            .text_size(px(9.))
            .text_color(rgb(p.subtle)),
        );
    let empty = items.is_empty();
    for name in [
        "Pitch", "Start", "Duration", "Channel", "Velocity", "Release",
    ] {
        let value_of = |i: &model::Item<'_>| match name {
            "Pitch" => u64::from(i.note.key),
            "Start" => i.tick(),
            "Duration" => i.note.duration_ticks,
            "Channel" => u64::from(i.note.channel) + 1,
            "Velocity" => u64::from(i.note.velocity),
            _ => u64::from(i.note.release_velocity),
        };
        let value = signal(
            items
                .first()
                .map(value_of)
                .filter(|first| items.iter().all(|i| value_of(i) == *first))
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        let s = s.clone();
        column = column.child(
            row()
                .h(px(46.))
                .flex_shrink_0()
                .gap(px(2.))
                .child(
                    caption(if name == "Start" { "Start tick" } else { name })
                        .text_size(px(9.))
                        .text_color(rgb(p.subtle)),
                )
                .child(
                    input()
                        .label(message(name))
                        .w(px(116.))
                        .px(px(5.))
                        .placeholder("—")
                        .disabled(empty)
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .h(px(24.))
                        .value(value)
                        .bg(rgb(if empty { p.raised } else { p.surface }))
                        .on_change(move |v: &str| value.set(v.into()))
                        .on_submit(move |v: &str| {
                            if let Ok(value) = v.parse::<u64>() {
                                commands::transform(&s, commands::Change::Field(name, value));
                            }
                        }),
                ),
        );
    }
    let q = s.clone();
    column = column
        .child(
            nsh_base::button()
                .disabled(empty || r.snap.get() == 0)
                .h(px(24.))
                .on_press(move || command(&q, "quantize"))
                .child(caption("Quantize").text_size(px(9.))),
        )
        .child(
            nsh_base::button()
                .h(px(24.))
                .rounded(px(4.))
                .bg(move || rgb(if r.velocity.get() { p.action } else { p.raised }))
                .on_press(move || r.velocity.set(!r.velocity.get_untracked()))
                .child(caption("Velocity lane").text_size(px(9.))),
        )
        .child(
            caption("Resolution 1/3840 note · integer ticks")
                .font_family("Cascadia Mono")
                .text_size(px(8.))
                .text_color(rgb(p.subtle)),
        );
    if c.is_none() {
        let channel = s.selected.get();
        if state
            .channels
            .iter()
            .any(|c| c.id == channel && c.kind == "instrument" && c.id != "metronome")
        {
            column = column.child(super::super::action("New MIDI region", move || {
                s.edit(Edit::NewMidiClip {
                    channel: channel.clone(),
                    start: r.cursor.get_untracked(),
                    length: Q * 4,
                })
            }));
        }
    }
    scroll()
        .w(px(168.))
        .flex_shrink_0()
        .border_r_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.surface))
        .child(column)
}
