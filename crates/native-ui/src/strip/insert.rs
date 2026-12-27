//! Inline effects and instrument inputs in both mixers.
use super::{faces::line_icon, local, popup};
use crate::{
    icons::{Icon, glyph},
    motion, palette,
};
use nsh_base::button;
use nsh_core::prelude::*;
use std::rc::Rc;

/// A missing processor uses the primary action (retry) instead of bypass.
/// Omit unavailable edit actions on protected slots or in performance mode.
pub struct Insert {
    pub name: String,
    pub instrument: bool,
    pub badge: &'static str,
    pub enabled: bool,
    pub missing: bool,
    pub grip: Option<AnyElement>,
    pub toggle: Option<Rc<dyn Fn()>>,
    pub remove: Option<Rc<dyn Fn()>>,
    pub options: Option<Rc<dyn Fn() -> AnyElement>>,
}

// Keep controls mounted throughout a pointer or focus transfer. Only the
// two side columns collapse, so the full name is available at rest.
fn reveal(child: impl IntoElement) -> impl IntoElement {
    view()
        .flex_shrink_0()
        .h_full()
        .max_w(px(0.))
        .overflow_hidden()
        .opacity(0.)
        .style_with(motion::fast)
        .group_hover_named("insert", |s| s.max_w(px(72.)).opacity(1.))
        .group_focus_within_named("insert", |s| s.max_w(px(72.)).opacity(1.))
        .child(child)
}

fn control(
    label: String,
    width: f32,
    danger: bool,
    press: Rc<dyn Fn()>,
) -> nsh_base::ButtonElement {
    let p = palette();
    button()
        .w(px(width))
        .h_full()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .accessibility_label(label.clone())
        .tooltip(crate::feedback::tip(text(label)))
        .style_with(motion::fast)
        .hover(move |s| {
            if danger {
                s.bg(rgb(p.danger))
            } else {
                s.bg(rgba(0xffffff2b))
            }
        })
        .active(|s| s.bg(rgba(0x00000040)))
        .app_class("focus-visible:bg-black/25")
        .on_press(move || press())
}

pub fn insert(slot: Insert, open: impl Fn() + 'static) -> impl IntoElement {
    let p = palette();
    let (top, bottom, edge, ink) = if slot.missing {
        (
            p.face_failed_top,
            p.face_failed_bottom,
            p.face_failed_edge,
            p.face_failed_ink,
        )
    } else if !slot.enabled {
        (
            p.face_bypassed_top,
            p.face_bypassed_bottom,
            p.face_bypassed_edge,
            p.face_bypassed_ink,
        )
    } else if slot.instrument {
        (
            p.face_instrument_top,
            p.face_instrument,
            p.face_instrument_edge,
            0xffffff,
        )
    } else {
        (
            p.face_audio_top,
            p.face_audio_bottom,
            p.face_audio_edge,
            0xffffff,
        )
    };
    let open: Rc<dyn Fn()> = Rc::new(open);
    let verb = if slot.missing {
        local("Retry", "重试")
    } else {
        local("Open plug-in", "打开插件")
    };
    let title = format!("{verb} · {}", slot.name);
    let click = open.clone();
    let row = view()
        .group_named("insert")
        .w_full()
        .h(px(if slot.instrument { 28. } else { 23. }))
        .flex_row()
        .items_center()
        .overflow_hidden()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(edge))
        .bg_linear_to_b()
        .gradient_from(rgb(top))
        .gradient_to(rgb(bottom))
        .style_with(motion::fast)
        .focus_within(move |s| s.border_color(rgb(p.focus)))
        .child(slot.grip.map(reveal))
        .child(
            button()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .px(px(3.))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .style_with(motion::fast)
                .hover(|s| s.bg(rgba(0xffffff14)))
                .active(|s| s.bg(rgba(0x00000028)))
                .app_class("focus-visible:bg-black/25")
                .accessibility_label(title.clone())
                .tooltip(crate::feedback::tip(text(title.clone())))
                .on_press(move || click())
                .child(
                    text(slot.name.clone())
                        .w_full()
                        .truncate()
                        .text_center()
                        .text_size(px(8.))
                        .text_color(rgb(ink)),
                ),
        );
    if slot.toggle.is_none() && slot.remove.is_none() && slot.options.is_none() {
        return row;
    }

    let badge = text(slot.badge)
        .text_size(px(7.))
        .font_family("Cascadia Mono")
        .text_color(rgb(ink));
    let mode = if let Some(options) = slot.options {
        let label = format!(
            "{} · {} · {}",
            slot.name,
            slot.badge,
            local("Plug-in settings", "插件设置")
        );
        let trigger = super::faces::trigger()
            .px(px(4.))
            .h(px(14.))
            .rounded(px(3.))
            .bg(rgba(0x00000030))
            .justify_center()
            .items_center()
            .label(label.clone())
            .tooltip(crate::feedback::tip(text(label)))
            .hover(|s| s.bg(rgba(0x00000066)))
            .app_class("focus-visible:bg-black/40")
            .child(badge);
        popup(trigger, move || options()).into_element()
    } else {
        view()
            .px(px(3.))
            .py(px(1.))
            .bg(rgba(0x00000030))
            .rounded(px(3.))
            .child(badge)
            .into_element()
    };
    let mut actions = view().h_full().flex_row().items_center().child(mode);
    if let Some(toggle) = slot.toggle {
        let action = if slot.missing {
            control(title, 18., false, open).child(line_icon(
                "M3 4v6h6M3 10a9 9 0 1 1 2 8",
                ink,
                10.,
            ))
        } else {
            let label = if slot.enabled {
                local("Bypass", "旁路")
            } else {
                local("Enable", "启用")
            };
            control(format!("{label} · {}", slot.name), 18., false, toggle)
                .selected(slot.enabled)
                .child(glyph(Icon::Power, 10., ink))
        };
        actions = actions.child(action);
    }
    if let Some(remove) = slot.remove {
        let label = format!("{} · {}", local("Remove", "移除"), slot.name);
        actions = actions.child(
            control(label, if slot.instrument { 22. } else { 18. }, true, remove)
                .child(super::trash_icon(ink, 10.)),
        );
    }
    row.child(reveal(actions))
}
