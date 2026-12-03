//! Native equivalents of Heron's shared UI controls. The palette is generated
//! from the same semantic tokens as the Vue desktop and Storybook.
use nsh_base::button;
use nsh_core::{element::Text, prelude::*};

include!(concat!(env!("OUT_DIR"), "/palette.rs"));
mod choice;
mod option_card;
pub use choice::choice;
pub use option_card::option_card;
pub mod brand;
pub mod icons;
pub mod master;
pub mod strip;

pub fn palette() -> Palette {
    if dark() { DARK } else { LIGHT }
}

pub fn caption(label: impl Fn() -> String + 'static) -> Text {
    text(label)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(|| rgb(palette().subtle))
}

pub fn heading(label: impl Fn() -> String + 'static) -> Text {
    text(label)
        .text_size(px(20.))
        .font_weight(FontWeight::BOLD)
        .text_color(|| rgb(palette().text))
}

pub fn control(
    label: impl Fn() -> String + 'static,
    pressed: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .min_h(px(26.))
        .px(px(9.))
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .border_1()
        .border_color(|| rgb(palette().border))
        .bg(|| rgb(palette().raised))
        .app_class("hover:opacity-80 active:opacity-70 focus-visible:outline-2")
        .on_press(pressed)
        .child(
            text(label)
                .text_size(px(12.))
                .text_color(|| rgb(palette().text)),
        )
}
