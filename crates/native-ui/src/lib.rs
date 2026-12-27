//! Shared NSH controls and the light and dark palettes generated from assets/styles.
use nsh_base::{ScrollbarLook, ScrollbarMode, ScrollbarTheme, button};
use nsh_core::{element::Text, prelude::*};

include!(concat!(env!("OUT_DIR"), "/palette.rs"));
mod choice;
mod option_card;
pub use choice::{choice, choice_with_trigger, form_choice};
pub use option_card::option_card;
pub mod brand;
pub mod icons;
pub mod master;
pub mod menu;
pub mod search;
pub mod strip;

pub fn palette() -> Palette {
    if dark() { DARK } else { LIGHT }
}

/// Reserve 16 px of content space for this overlay when the viewport scrolls.
pub fn vertical_scrollbar() -> ScrollbarTheme {
    let mut look = ScrollbarLook::default();
    look.class = Some("absolute top-0 right-0 bottom-0 w-[16px] px-[3px] py-[14px] bg-[#f1f1f1] dark:bg-[#2c2c2c]".into());
    look.thumb_class = Some("w-full rounded-full bg-[#9f9f9f] hover:bg-[#b4b4b4]".into());
    let mut theme = ScrollbarTheme::default();
    theme.mode = ScrollbarMode::Always;
    theme.vertical = Some(look);
    theme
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
