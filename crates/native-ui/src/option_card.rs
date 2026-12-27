use crate::{
    feedback,
    icons::{Icon, glyph},
    motion, palette,
};
use nsh_base::button;
use nsh_core::prelude::*;

/// The same preview, label, radio indicator and description used by UiChoiceCard.
pub fn option_card(
    label: impl Fn() -> String + 'static,
    description: impl Fn() -> String + 'static,
    icon: Icon,
    selected: impl Fn() -> bool + Copy + 'static,
    preview: Option<AnyElement>,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .flex_1()
        .min_w(px(0.))
        .p(px(10.))
        .rounded(px(10.))
        .border_1()
        .group()
        .selected(selected)
        .cursor_pointer()
        .style_with(motion::fast)
        .focus_visible(feedback::focus_ring)
        .style_when(selected, |s| {
            s.inset_ring(px(1.))
                .inset_ring_color(|| rgb(palette().action))
        })
        .hover(move |s| {
            s.style_when(
                move || !selected(),
                |s| {
                    s.bg(|| rgb(palette().hover))
                        .border_color(|| rgb(palette().strong))
                },
            )
        })
        .active(move |s| s.style_when(move || !selected(), |s| s.bg(|| rgb(palette().raised))))
        .accessibility_label(label())
        .border_color(move || {
            rgb(if selected() {
                palette().action
            } else {
                palette().border
            })
        })
        .bg(move || {
            if selected() {
                let p = palette();
                rgb(p.surface).blend(rgba((p.action << 8) | if dark() { 36 } else { 31 }))
            } else {
                rgba(0)
            }
        })
        .on_press(press)
        .child(
            view()
                .w_full()
                .gap(px(7.))
                .child(preview)
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .items_center()
                        .child(dynamic(move || glyph(icon, 14., palette().action)))
                        .child(
                            text(label)
                                .flex_1()
                                .style_with(motion::fast)
                                .text_color(move || {
                                    rgb(if selected() {
                                        palette().text
                                    } else {
                                        palette().muted
                                    })
                                })
                                .group_hover(|s| s.text_color(|| rgb(palette().text)))
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            view()
                                .size(px(7.))
                                .rounded(px(4.))
                                .border_1()
                                .style_with(motion::fast)
                                .group_hover(move |s| {
                                    s.style_when(
                                        move || !selected(),
                                        |s| s.border_color(|| rgb(palette().action)),
                                    )
                                })
                                .border_color(move || {
                                    rgb(if selected() {
                                        palette().action
                                    } else {
                                        palette().strong
                                    })
                                })
                                .bg(move || {
                                    if selected() {
                                        rgb(palette().action)
                                    } else {
                                        rgba(0)
                                    }
                                }),
                        ),
                )
                .child(
                    text(description)
                        .pl(px(22.))
                        .text_size(px(7.))
                        .text_color(|| rgb(palette().muted)),
                ),
        )
}
