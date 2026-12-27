//! NSH's desktop menus supply navigation and placement. The host supplies
//! all visuals, including the background of each submenu.
use crate::palette;
use nsh_core::prelude::*;

pub fn popup_class() -> String {
    let p = palette();
    format!(
        "min-w-[224px] max-w-[380px] p-1 rounded-lg border border-[#{:06x}] bg-[#{:06x}] text-[#{:06x}] shadow-lg",
        p.strong, p.raised, p.text
    )
}

pub fn item_class() -> String {
    let p = palette();
    format!(
        "flex-row items-center min-h-[28px] px-[10px] rounded text-[12px] text-[#{:06x}] hover:bg-[#{:06x}] focus:bg-[#{:06x}] aria-expanded:bg-[#{:06x}] disabled:opacity-50",
        p.text, p.hover, p.hover, p.hover
    )
}

pub fn shortcut_class() -> String {
    format!("ml-5 text-[11px] text-[#{:06x}]", palette().subtle)
}

pub fn separator_class() -> String {
    format!("my-1 h-px bg-[#{:06x}]", palette().border)
}

pub fn application_bar() -> impl IntoElement {
    nsh_base::menu_bar()
        .title_class(|| {
            let p = palette();
            Some(SharedString::from(format!(
                "px-2 h-[28px] justify-center rounded text-xs hover:bg-[#{:06x}] focus:bg-[#{:06x}] aria-expanded:bg-[#{:06x}]",
                p.hover, p.hover, p.hover
            )))
        })
        .popup_class(|| Some(popup_class().into()))
        .item_class(|| Some(item_class().into()))
        .shortcut_class(|| Some(shortcut_class().into()))
        .separator_class(|| Some(separator_class().into()))
        .check_class(|| Some(format!("w-4 text-[#{:06x}]", palette().action).into()))
}
