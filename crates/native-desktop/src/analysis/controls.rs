use crate::i18n::message;
use heron_native_ui::palette;
use nsh_base::button;
use nsh_core::prelude::*;

pub(super) fn pill(
    label: &'static str,
    primary: bool,
    disabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    button()
        .flex_row()
        .gap(px(6.))
        .h(px(24.))
        .px(px(12.))
        .rounded(px(10.))
        .items_center()
        .justify_center()
        .disabled(disabled)
        .style_with(move |v| if disabled { v.opacity(0.45) } else { v })
        .bg(rgb(if primary { p.text } else { p.hover }))
        .accessibility_label(message(label))
        .on_press(press)
        .child((label == "Analyze").then(|| {
            canvas(
                Painter::new()
                    .stroke_color(rgb(p.inverse))
                    .line_width(1.)
                    .begin_path()
                    .move_to(0., 7.)
                    .line_to(3., 7.)
                    .line_to(5., 2.)
                    .line_to(8., 12.)
                    .line_to(10., 7.)
                    .line_to(14., 7.)
                    .stroke(),
            )
            .w(px(14.))
            .h(px(14.))
        }))
        .child(
            text(message(label))
                .font_weight(FontWeight::BOLD)
                .text_size(px(12.))
                .text_color(rgb(if primary { p.inverse } else { p.text })),
        )
}

pub(super) fn check(label: &'static str, state: Signal<bool>) -> impl IntoElement {
    let p = palette();
    button()
        .h(px(16.))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .bg(rgba(0))
        .accessibility_label(message(label))
        .on_press(move || state.update(|on| *on = !*on))
        .child(
            view()
                .w(px(14.))
                .h(px(14.))
                .rounded(px(4.))
                .border_1()
                .border_color(move || rgb(if state.get() { p.action } else { p.strong }))
                .bg(move || rgb(if state.get() { p.action } else { p.hover }))
                .items_center()
                .justify_center()
                .child(
                    text(move || if state.get() { "✓" } else { "" })
                        .text_color(rgb(p.inverse))
                        .text_size(px(12.)),
                ),
        )
        .child(
            text(message(label))
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted)),
        )
}

pub(super) fn segment(
    labels: &'static [&'static str],
    selected: impl Fn() -> usize + 'static,
    set: impl Fn(usize) + 'static,
) -> impl IntoElement {
    use std::rc::Rc;
    let p = palette();
    let selected = Rc::new(selected);
    let set = Rc::new(set);
    let mut bar = view()
        .h(px(24.))
        .p(px(2.))
        .rounded(px(6.))
        .bg(rgb(p.hover))
        .flex_row()
        .items_center();
    for (i, label) in labels.iter().enumerate() {
        let get = selected.clone();
        let change = set.clone();
        bar = bar.child(
            button()
                .h(px(20.))
                .px(px(8.))
                .rounded(px(4.))
                .justify_center()
                .items_center()
                .style_with(move |v| {
                    if get() == i {
                        v.bg(rgb(p.surface)).shadow_sm()
                    } else {
                        v.bg(rgba(0))
                    }
                })
                .on_press(move || change(i))
                .child(
                    text(message(label))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        );
    }
    bar
}
