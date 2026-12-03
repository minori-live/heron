use crate::{
    icons::{Icon, glyph},
    palette,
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
        .accessibility_label(label())
        .border_color(move || {
            rgb(if selected() {
                palette().action
            } else {
                palette().border
            })
        })
        .bg(move || {
            rgb(if selected() {
                palette().track_selected
            } else {
                palette().canvas
            })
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
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            view()
                                .w(px(8.))
                                .h(px(8.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(move || {
                                    rgb(if selected() {
                                        palette().action
                                    } else {
                                        palette().strong
                                    })
                                })
                                .bg(move || {
                                    rgb(if selected() {
                                        palette().action
                                    } else {
                                        palette().canvas
                                    })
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
