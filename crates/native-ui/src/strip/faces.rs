use super::{local, tint};
use crate::{
    icons::{Icon, glyph},
    palette,
};
use nsh_base::button;
use nsh_core::{element::ImageSrc, prelude::*};

pub fn mixer_title(label: String) -> impl IntoElement {
    text(label.to_uppercase())
        .flex_1()
        .font_weight(FontWeight::BOLD)
        .text_size(px(8.))
        .text_color(|| rgb(palette().muted))
}

fn toolbar_button() -> nsh_base::ButtonElement {
    let p = palette();
    button()
        .rounded(px(4.))
        .cursor_pointer()
        .style_with(crate::motion::fast)
        .hover(move |s| s.bg(rgb(p.hover)))
        .active(move |s| s.bg(rgb(p.sunken)))
        .app_class("focus-visible:outline-2 disabled:cursor-default")
}
pub fn add_channel_button(
    label: String,
    description: String,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    toolbar_button()
        .h(px(25.))
        .px(px(12.))
        .rounded(px(11.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.raised))
        .items_center()
        .justify_center()
        .accessibility_label(description)
        .on_press(press)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(glyph(Icon::Plus, 12., p.text))
                .child(
                    text(label)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
}
pub(super) fn line_icon(path: &str, color: u32, sz: f32) -> impl IntoElement + use<> {
    let content = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#{color:06x}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"##
    );
    svg(ImageSrc::svg_markup(&content)).w(px(sz)).h(px(sz))
}
pub fn history_button(
    label: String,
    redo: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    let path = if redo {
        "M21 4v6h-6 M20 10a8 8 0 1 0 0 7"
    } else {
        "M3 4v6h6 M4 10a8 8 0 1 1 0 7"
    };
    toolbar_button()
        .w(px(37.))
        .h(px(25.))
        .items_center()
        .justify_center()
        .disabled(!enabled)
        .accessibility_label(label)
        .on_press(press)
        .child(line_icon(
            path,
            if enabled { p.muted } else { p.faint },
            14.,
        ))
}
pub fn channel_menu(name: String, body: impl Fn() -> AnyElement + 'static) -> impl IntoElement {
    super::popup(
        trigger()
            .w(px(19.))
            .h(px(22.))
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .hover(|s| s.bg(rgb(palette().hover)))
            .label(format!("{} · {name}", local("Channel menu", "声道菜单")))
            .child(line_icon(
                "M4 12h.8 M11.5 12h.8 M19 12h.8",
                palette().muted,
                15.,
            )),
        body,
    )
}

pub(super) fn trigger() -> nsh_core::element::View {
    view()
        .accessible(true)
        .focusable(true)
        .role(AccessibilityRole::Button)
        .style_with(crate::motion::fast)
        .app_class("focus-visible:outline-2")
        .cursor_pointer()
}

/// The graphic on an empty insert/send stays blank until a processor or bus is assigned.
pub fn empty_slot(label: String, send: bool) -> nsh_core::element::View {
    empty(label, send, if send { 25. } else { 23. })
}

pub fn empty_instrument(label: String) -> impl IntoElement {
    empty(label, false, 28.)
}

pub fn send_target(label: String) -> nsh_core::element::View {
    let p = palette();
    trigger()
        .w_full()
        .h(px(23.))
        .px(px(3.))
        .justify_center()
        .hover(|s| s.bg(rgba(0xffffff22)))
        .active(|s| s.bg(rgba(0x00000030)))
        .label(label.clone())
        .child(
            text(label)
                .truncate()
                .w_full()
                .text_center()
                .text_size(px(9.))
                .text_color(rgb(p.face_send_ink)),
        )
}

pub fn send_row(
    pre: bool,
    enabled: bool,
    knob: impl IntoElement,
    destination: impl IntoElement,
) -> impl IntoElement {
    let p = palette();
    let knob = view()
        .w(px(24.))
        .items_center()
        .flex_shrink_0()
        .disabled(!enabled)
        .pointer_events(if enabled {
            PointerEvents::Auto
        } else {
            PointerEvents::None
        })
        .child(knob);
    let destination = view().flex_1().min_w(px(0.)).child(destination);
    let row = view()
        .flex_row()
        .w_full()
        .h(px(25.))
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(p.face_send_edge))
        .overflow_hidden()
        .bg_linear_to_b()
        .gradient_from(rgb(p.face_send_top))
        .gradient_to(rgb(p.face_send_bottom))
        .when(!enabled, |s| s.saturate(0.2).opacity(0.62));
    if pre {
        row.child(knob).child(destination)
    } else {
        row.child(destination).child(knob)
    }
}

fn empty(label: String, send: bool, height: f32) -> nsh_core::element::View {
    let p = palette();
    trigger()
        .w_full()
        .h(px(height))
        .px(px(6.))
        .justify_center()
        .items_end()
        .rounded(px(6.))
        .bg(rgb(p.face_empty))
        .border_1()
        .border_color(rgb(p.face_empty_edge))
        .hover(move |s| s.bg(rgb(p.hover)).border_color(rgb(p.strong)))
        .active(move |s| s.bg(rgb(p.raised)))
        .expanded(move |s| s.bg(rgb(p.hover)).border_color(rgb(p.strong)))
        .label(label.clone())
        .tooltip(crate::feedback::tip(text(label)))
        .child(send.then(|| line_icon("m6 9 6 6 6-6", p.face_empty_ink, 12.)))
}
pub(super) fn inactive(label: String, shade: u32, ink: u32) -> impl IntoElement {
    let p = palette();
    view()
        .h(px(25.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(tint(shade, p.mix_edge, 60)))
        .bg(rgb(tint(shade, p.mix_edge, 25)))
        .items_center()
        .justify_center()
        .child(
            text(label)
                .text_size(px(8.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(tint(shade, ink, 54))),
        )
}
pub fn input_button(
    label: String,
    value: String,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    super::popup(
        trigger()
            .w_full()
            .h(px(28.))
            .px(px(6.))
            .justify_center()
            .hover(|s| s.bg(rgba(0xffffff22)))
            .active(|s| s.bg(rgba(0x00000030)))
            .app_class("aria-expanded:bg-black/25")
            .label(label)
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .gap(px(2.))
                    .justify_between()
                    .items_center()
                    .child(
                        text(value)
                            .truncate()
                            .text_size(px(9.))
                            .font_family("Cascadia Mono")
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff)),
                    )
                    .child(line_icon("m6 9 6 6 6-6", 0xffffff, 11.)),
            ),
        body,
    )
}
pub fn format_toggle(stereo: bool, enabled: bool, toggle: impl Fn() + 'static) -> impl IntoElement {
    let path = if stereo {
        "M1 9h3l1-2 2 4 2-3 2 2 1-1h9 M1 15h3l1-2 2 4 2-3 2 2 1-1h9"
    } else {
        "M1 12h3l1-2 2 4 2-3 2 2 1-1h9"
    };
    button()
        .cursor_pointer()
        .style_with(crate::motion::fast)
        .hover(|s| s.bg(rgba(0xffffff22)))
        .active(|s| s.bg(rgba(0x00000030)))
        .app_class("focus-visible:bg-black/25 disabled:cursor-default")
        .w(px(22.))
        .h(px(27.))
        .items_center()
        .justify_center()
        .disabled(!enabled)
        .accessibility_label(if stereo {
            local("Switch to mono", "切换到单声道")
        } else {
            local("Switch to stereo", "切换到立体声")
        })
        .on_press(toggle)
        .child(line_icon(path, 0xffffff, 17.))
}
pub fn input_capsule(route: impl IntoElement, format: impl IntoElement) -> impl IntoElement {
    let p = palette();
    view()
        .w_full()
        .h(px(28.))
        .flex_row()
        .items_center()
        .rounded(px(5.))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(p.face_audio_edge))
        .bg_linear_to_b()
        .gradient_from(rgb(p.face_audio_top))
        .gradient_to(rgb(p.face_audio_bottom))
        .child(view().flex_1().child(route))
        .child(format)
}

pub fn channel_color(
    label: String,
    color: u32,
    choose: impl Fn(u32) + 'static,
) -> impl IntoElement {
    use nsh_base::{ColorPickerEvent, color_area, color_field, color_picker, color_slider};
    use std::rc::Rc;
    let choose = Rc::new(choose);
    let swatch = trigger()
        .w(px(33.))
        .h(px(24.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(palette().mix_edge))
        .bg(rgb(color))
        .hover(move |s| s.bg(rgb(tint(color, 0xffffff, 14))))
        .label(label.clone());
    view()
        .flex_row()
        .justify_between()
        .items_center()
        .child(text(label.clone()).text_size(px(12.)))
        .child(super::popup(swatch, move || {
            let select = choose.clone();
            color_picker()
                .default_value(Hsla::from(rgb(color)))
                .on_change_end(move |event: &ColorPickerEvent| {
                    if let ColorPickerEvent::ChangeEnd(_, hex) = event
                        && let Ok(value) = u32::from_str_radix(hex.trim_start_matches('#'), 16)
                        && value <= 0xffffff
                        && value != color
                    {
                        select(value);
                    }
                })
                .child(
                    view()
                        .gap(px(8.))
                        .child(
                            color_area()
                                .accessibility_label(label.clone())
                                .panel_class("rounded")
                                .thumb_class("size-3 rounded-full border-2 border-white")
                                .fill_thumb(true)
                                .w(px(191.))
                                .h(px(112.)),
                        )
                        .child(
                            color_slider()
                                .accessibility_label(local("Hue", "色相"))
                                .track_class("h-2 rounded-full")
                                .thumb_class("size-3 rounded-full border-2 border-white")
                                .fill_thumb(true)
                                .w(px(191.))
                                .h(px(15.)),
                        )
                        .child(
                            color_field()
                                .accessibility_label(local("Hex color", "十六进制颜色"))
                                .px(px(5.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(palette().mix_edge))
                                .h(px(25.)),
                        ),
                )
                .into_element()
        }))
}
