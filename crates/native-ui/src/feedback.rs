//! Pointer and keyboard states shared by controls of different densities.
//! The caller owns the geometry, label, selection and command.
use crate::{motion, palette};
use nsh_base::{ButtonElement, CheckboxElement};
use nsh_core::{
    element::{ImageSrc, StyleRefinement, Text, View, svg},
    prelude::*,
};

// The translucent tokens in assets/styles/tokens.css depend on the surface
// beneath the control. Keep their alpha instead of flattening against canvas.
pub fn fill() -> Rgba {
    rgba(if dark() { 0xffffff0f } else { 0x1b1d230d })
}

pub fn fill_hover() -> Rgba {
    rgba(if dark() { 0xffffff1a } else { 0x1b1d2317 })
}

pub fn glass_edge() -> Rgba {
    rgba(if dark() { 0xffffff17 } else { 0x181c281a })
}

/// NSH supplies the hint overlay and delay. Its contents need a surface of
/// their own and must never intercept a press on the control underneath.
pub fn tip(label: Text) -> AnyElement {
    view()
        .pointer_events(nsh_core::PointerEvents::None)
        .max_w(|| px((window().width.0 - 32.).clamp(1., 352.)))
        .px(px(12.))
        .py(px(8.))
        .border_1()
        .border_color(|| rgb(palette().border))
        .rounded(px(10.))
        .bg(|| rgb(palette().raised))
        .shadow_md()
        .child(
            label
                .min_w(px(0.))
                .whitespace_normal()
                .number_of_lines(5u32)
                .text_overflow(nsh_core::EllipsizeMode::Tail)
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(|| rgb(palette().text)),
        )
        .into_element()
}

pub fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    style
        .outline(px(2.))
        .outline_color(|| rgb(palette().focus))
        .outline_offset(px(2.))
        .ring(px(3.))
        .ring_color(|| rgba((palette().focus << 8) | 82))
}

fn action(button: ButtonElement) -> ButtonElement {
    button
        .style_with(motion::fast)
        .cursor_pointer()
        .focus_visible(focus_ring)
        .disabled_style(|s| s.opacity(0.55))
}

pub fn primary(button: ButtonElement) -> ButtonElement {
    action(button)
        .hover(|s| s.bg(|| rgb(palette().emphasis_hover)))
        .active(|s| {
            s.bg(|| {
                let p = palette();
                rgb(p.emphasis).blend(rgba((p.canvas << 8) | 46))
            })
        })
}

pub fn danger(button: ButtonElement) -> ButtonElement {
    action(button)
        .hover(|s| s.bg(|| rgb(palette().danger_hover)))
        .active(|s| s.bg(|| rgb(palette().danger)))
}

pub fn secondary(button: ButtonElement) -> ButtonElement {
    ghost(button).bg(fill).border_color(glass_edge)
}

/// Translucent fill lets a toolbar, card or dialog retain its own surface.
pub fn ghost(button: ButtonElement) -> ButtonElement {
    action(button)
        .hover(|s| s.bg(fill_hover).border_color(glass_edge))
        .active(|s| s.bg(fill))
}

/// Apply states to the node NSH turns into the keyboard-focusable combobox.
pub fn select_trigger(trigger: View) -> View {
    trigger
        .border_1()
        .border_color(|| rgb(palette().border))
        .bg(|| {
            rgb(if dark() {
                palette().raised
            } else {
                palette().surface
            })
        })
        .style_with(motion::fast)
        .hover(|s| {
            s.border_color(|| rgb(palette().strong))
                .bg(|| rgb(palette().surface))
        })
        .active(|s| s.bg(|| rgb(palette().sunken)))
        .focus_visible(|s| focus_ring(s).outline_offset(px(1.)))
        .disabled_style(|s| s.opacity(0.55))
}

/// The entire label is a press target, but the ring belongs on the indicator.
pub fn checkbox(checked: impl Fn() -> bool + Copy + 'static) -> CheckboxElement {
    let tick = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="m2.5 6.2 2.1 2.1 4.9-5" fill="none" stroke="#{:06x}" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"/></svg>"##,
        palette().action_text
    );
    nsh_base::checkbox()
        .checked(checked)
        .group()
        .cursor_pointer()
        .flex_row()
        .items_start()
        .gap(px(8.))
        .disabled_style(|s| s.opacity(0.55))
        .indicator_style(move |s| {
            let p = palette();
            let indicator = motion::fast(s)
                .size(px(14.))
                .flex_shrink_0()
                .mt(px(1.))
                .rounded(px(4.))
                .border_1()
                .items_center()
                .justify_center()
                .group_focus_visible(focus_ring);
            if checked() {
                indicator.bg(rgb(p.action)).border_color(rgb(p.action))
            } else {
                indicator
                    .border_color(rgb(p.strong))
                    .bg(fill())
                    .group_hover(move |s| s.border_color(rgb(p.subtle)).bg(fill_hover()))
            }
        })
        .indicator(
            svg(ImageSrc::svg_markup(&tick))
                .size(px(11.))
                .style_with(motion::fast)
                .opacity(move || if checked() { 1_f32 } else { 0_f32 }),
        )
}
