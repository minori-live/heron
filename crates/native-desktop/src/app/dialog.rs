//! Shared window-local dialog surface. The owner keeps the draft and decides
//! when it is safe to dismiss it, including while an operation is in flight.
use crate::i18n::{caption, message};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_base::{ButtonElement, button, dialog};
use nsh_core::{element::View, prelude::*};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum, Default)]
pub enum DialogTone {
    Primary,
    #[default]
    Secondary,
    Danger,
}

pub(super) fn button_for(
    label: String,
    tone: DialogTone,
    press: impl Fn() + 'static,
) -> ButtonElement {
    let p = palette();
    let (fill, border, ink, hover) = match tone {
        DialogTone::Primary => (p.text, p.text, p.inverse, p.text),
        DialogTone::Secondary => (p.raised, p.strong, p.text, p.hover),
        DialogTone::Danger => (p.raised, p.border, p.record, p.hover),
    };
    button()
        .min_h(px(32.))
        .min_w(px(76.))
        .px(px(13.))
        .py(px(5.))
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(fill))
        .app_class("active:opacity-75 disabled:opacity-45 focus-visible:outline-2")
        .hover(move |s| s.bg(rgb(hover)).border_color(rgb(p.action)))
        .accessibility_label(label.clone())
        .on_press(press)
        .child(
            text(label)
                .text_center()
                .text_color(rgb(ink))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::SEMIBOLD),
        )
}

pub(crate) fn primary(label: &'static str, press: impl Fn() + 'static) -> ButtonElement {
    button_for(message(label), DialogTone::Primary, press)
}

pub(crate) fn secondary(label: &'static str, press: impl Fn() + 'static) -> ButtonElement {
    button_for(message(label), DialogTone::Secondary, press)
}

pub(crate) fn danger(label: &'static str, press: impl Fn() + 'static) -> ButtonElement {
    button_for(message(label), DialogTone::Danger, press)
}

pub(crate) fn actions() -> View {
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .pt(px(4.))
}

pub(super) fn close_button(
    busy: impl Fn() -> bool + 'static,
    dismiss: impl Fn() + 'static,
) -> ButtonElement {
    let p = palette();
    button()
        .w(px(30.))
        .h(px(30.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .app_class("active:opacity-75 disabled:opacity-40 focus-visible:outline-2")
        .hover(move |s| s.bg(rgb(p.hover)))
        .accessibility_label(message("Close"))
        .disabled(busy)
        .on_press(dismiss)
        .child(glyph(Icon::X, 16., p.muted))
}

pub(crate) fn panel(
    title: &'static str,
    width: f32,
    dismiss: impl Fn() + 'static,
    inner: impl IntoElement,
) -> impl IntoElement {
    guarded(title, width, || false, dismiss, inner)
}

pub(crate) fn guarded(
    title: &'static str,
    width: f32,
    busy: impl Fn() -> bool + Copy + 'static,
    dismiss: impl Fn() + 'static,
    inner: impl IntoElement,
) -> impl IntoElement {
    frame(message(title), width, busy, dismiss, inner, None)
}

pub(crate) fn frame(
    title: String,
    width: f32,
    busy: impl Fn() -> bool + Copy + 'static,
    dismiss: impl Fn() + 'static,
    inner: impl IntoElement,
    footer: Option<AnyElement>,
) -> impl IntoElement {
    let dismiss = Rc::new(dismiss);
    let cancel = dismiss.clone();
    dialog()
        .label(title.clone())
        .animation(ModalAnimation::Fade)
        .close_on_escape(false)
        .on_cancel(move || {
            if !busy() {
                cancel();
            }
        })
        .child(
            view()
                .w_full()
                .h_full()
                .font_family("Inter")
                .text_color(|| rgb(palette().text))
                .items_center()
                .justify_center()
                .bg(|| rgba(if dark() { 0x08090c9e } else { 0x181c2852 }))
                .child(
                    view()
                        .w(move || px(width.min((window().width.0 - 32.).max(1.))))
                        .max_h(move || px((window().height.0 - 80.).max(1.)))
                        .min_h(px(0.))
                        .rounded(px(12.))
                        .shadow_lg()
                        .overflow_hidden()
                        .border_1()
                        .border_color(|| rgb(palette().border))
                        .bg(|| rgb(palette().surface))
                        .child(
                            view()
                                .flex_row()
                                .flex_shrink_0()
                                .items_center()
                                .min_h(px(52.))
                                .pl(px(20.))
                                .pr(px(12.))
                                .py(px(10.))
                                .gap(px(12.))
                                .border_b_1()
                                .border_color(|| rgb(palette().border))
                                .child(
                                    text(title)
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_size(px(16.))
                                        .line_height(px(22.))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(close_button(busy, move || dismiss())),
                        )
                        .child(
                            scroll()
                                .min_h(px(0.))
                                .flex_shrink(1.)
                                .child(view().px(px(20.)).py(px(16.)).child(inner)),
                        )
                        .child(footer.map(|buttons| {
                            view()
                                .flex_shrink_0()
                                .border_t_1()
                                .border_color(|| rgb(palette().border))
                                .px(px(20.))
                                .pt(px(8.))
                                .pb(px(12.))
                                .child(buttons)
                        })),
                ),
        )
}

pub(crate) fn recovery(
    title: &'static str,
    path: std::path::PathBuf,
    busy: Signal<bool>,
    status: Signal<String>,
    cancel: impl Fn() + Copy + 'static,
    recover: impl Fn() + 'static,
    open_saved: impl Fn() + 'static,
) -> impl IntoElement {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let inner = view().gap(px(12.))
        .child(text(name).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD))
        .child(caption("Recover the edits to keep working, or discard them and open the last saved version.")
            .text_size(px(13.)).line_height(px(20.)).text_color(|| rgb(palette().muted)))
        .child(when(move || !status.with(String::is_empty), move || {
            text(move || status.get()).text_size(px(12.)).text_color(|| rgb(palette().record))
        }))
        .child(actions()
            .child(danger("Discard edits and open saved", open_saved).disabled(move || busy.get()))
            .child(view().flex_1())
            .child(secondary("Cancel", cancel).disabled(move || busy.get()))
            .child(primary("Recover edits", recover).disabled(move || busy.get())));
    guarded(title, 532., move || busy.get(), cancel, inner)
}
