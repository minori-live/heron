//! Shared window-local dialog surface. The owner keeps the draft and decides
//! when it is safe to dismiss it, including while an operation is in flight.
use crate::i18n::message;
use heron_native_ui::{feedback, motion, palette};
use nsh_base::{ButtonElement, button, dialog};
use nsh_core::element::AccessibilityRole;
use nsh_core::{element::View, prelude::*};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum, Default)]
pub enum DialogTone {
    Primary,
    #[default]
    Secondary,
    Danger,
}

pub(crate) fn button_for(
    label: String,
    tone: DialogTone,
    press: impl Fn() + 'static,
) -> ButtonElement {
    action_button(label, tone, 24., 14., press)
}

pub(crate) fn compact(
    label: &'static str,
    tone: DialogTone,
    press: impl Fn() + 'static,
) -> ButtonElement {
    action_button(message(label), tone, 24., 12., press)
}

pub(super) fn alert_action(
    label: String,
    tone: DialogTone,
    press: impl Fn() + 'static,
) -> ButtonElement {
    action_button(label, tone, 40., 16., press)
}

fn action_button(
    label: String,
    tone: DialogTone,
    height: f32,
    font: f32,
    press: impl Fn() + 'static,
) -> ButtonElement {
    let p = palette();
    let button = button().border_1().border_color(rgba(0));
    let (control, ink) = match tone {
        DialogTone::Primary => (
            feedback::primary(button).bg(rgb(p.emphasis)),
            p.emphasis_text,
        ),
        DialogTone::Secondary if height == 24. => (feedback::ghost(button), p.muted),
        DialogTone::Secondary => (feedback::secondary(button), p.text),
        DialogTone::Danger => (feedback::danger(button).bg(rgb(p.danger)), p.danger_text),
    };
    control
        .group()
        .min_h(px(height))
        .px(px(if font == 12. { 8. } else { 20. }))
        .items_center()
        .justify_center()
        .rounded(px(24.))
        .accessibility_label(label.clone())
        .on_press(press)
        .child(
            text(label)
                .text_center()
                .text_color(rgb(ink))
                .style_with(motion::fast)
                .group_hover(move |s| {
                    s.style_when(tone == DialogTone::Secondary, |s| s.text_color(rgb(p.text)))
                })
                .text_size(px(font))
                .line_height(px(font * 1.2))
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
        .gap(px(12.))
}

pub(super) fn close_button(
    busy: impl Fn() -> bool + 'static,
    dismiss: impl Fn() + 'static,
) -> ButtonElement {
    feedback::ghost(button())
        .group()
        .w(px(32.))
        .h(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(16.))
        .accessibility_label(message("Close"))
        .disabled(busy)
        .on_press(dismiss)
        .child(
            text("×")
                .text_size(px(22.))
                .line_height(px(22.))
                .style_with(motion::fast)
                .text_color(|| rgb(palette().muted))
                .group_hover(|s| s.text_color(|| rgb(palette().text))),
        )
}

fn inset() -> Points {
    px(if window().width.0 <= 480. { 16. } else { 24. })
}

fn eyebrow(label: String) -> impl IntoElement {
    text(label.to_uppercase())
        .text_size(px(12.))
        .line_height(px(18.))
        .letter_spacing(px(1.2))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(|| rgb(palette().accent))
}

fn paragraph(copy: impl Fn() -> String + 'static) -> impl IntoElement {
    text(copy)
        .text_size(px(14.))
        .line_height(px(21.))
        .text_color(|| rgb(palette().muted))
}

fn modal(
    label: impl Fn() -> String + 'static,
    width: f32,
    alert: bool,
    busy: impl Fn() -> bool + Copy + 'static,
    dismiss: impl Fn() + 'static,
    inner: impl IntoElement,
) -> impl IntoElement {
    let margin = || if window().width.0 <= 480. { 8. } else { 16. };
    // Native title-bar controls stay above NSH overlays. Reserve their row
    // when the panel can extend under them in a small window.
    let top_inset = move || {
        let bar = nsh_core::element::desktop::title_bar();
        let win = window();
        if win.width.0 - width < 2. * bar.left.0.max(bar.right.0) && win.height.0 < 812. {
            38. - margin()
        } else {
            0.
        }
    };
    let dismiss = Rc::new(dismiss);
    let cancel = dismiss.clone();
    dialog()
        .role(if alert {
            AccessibilityRole::AlertDialog
        } else {
            AccessibilityRole::Dialog
        })
        .label(label)
        .animation(ModalAnimation::Fade)
        .close_on_escape(false)
        .on_cancel(move || {
            if !busy() {
                cancel()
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
                .pt(move || px(top_inset()))
                .style_with(move |s| if alert { s } else { s.backdrop_blur(px(6.)) })
                .child((!alert).then(|| {
                    view().absolute().inset_0().on_press(move || {
                        if !busy() {
                            dismiss()
                        }
                    })
                }))
                .bg(|| rgba(if dark() { 0x08090c9e } else { 0x181c2852 }))
                .child(
                    view()
                        .w(move || px(width.min((window().width.0 - 2. * margin()).max(1.))))
                        .max_h(move || {
                            px((window().height.0 - 2. * margin() - top_inset()).clamp(1., 736.))
                        })
                        .min_h(px(0.))
                        .rounded(px(22.))
                        .shadow_lg()
                        .overflow_hidden()
                        .border_1()
                        .border_color(|| rgb(palette().border))
                        .bg(|| rgb(palette().surface))
                        .child(inner),
                ),
        )
}

pub(crate) struct Header<T> {
    pub title: T,
    pub category: &'static str,
    pub description: String,
}

pub(crate) fn form(
    header: Header<impl Fn() -> String + 'static>,
    width: f32,
    busy: impl Fn() -> bool + Copy + 'static,
    dismiss: impl Fn() + 'static,
    inner: impl IntoElement,
    footer: Option<AnyElement>,
) -> impl IntoElement {
    let dismiss = Rc::new(dismiss);
    let cancel = dismiss.clone();
    let Header {
        title,
        category,
        description,
    } = header;
    let title = computed(title);
    let heading = view()
        .flex_row()
        .items_start()
        .gap(px(16.))
        .flex_shrink_0()
        .px(inset)
        .py(px(20.))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(8.))
                .child((!category.is_empty()).then(|| eyebrow(message(category))))
                .child(
                    text(move || title.get())
                        .text_size(px(22.))
                        .line_height(px(22.))
                        .letter_spacing(px(-0.6))
                        .font_weight(FontWeight(750)),
                )
                .child((!description.is_empty()).then(|| paragraph(move || description.clone()))),
        )
        .child(when(
            move || !busy(),
            move || {
                let dismiss = dismiss.clone();
                close_button(busy, move || dismiss())
            },
        ));
    let body = view()
        .min_h(px(0.))
        .flex_shrink(1.)
        .child(heading)
        .child(
            scroll()
                .min_h(px(0.))
                .flex_shrink(1.)
                .scrollbar(heron_native_ui::vertical_scrollbar())
                .child(
                    view()
                        .pl(inset)
                        .pr(|| inset() + px(16.))
                        .py(px(24.))
                        .child(inner),
                ),
        )
        .child(footer.map(|buttons| {
            view()
                .flex_shrink_0()
                .border_t_1()
                .border_color(|| rgb(palette().border))
                .px(inset)
                .py(px(16.))
                .child(buttons)
        }));
    modal(
        move || title.get(),
        width,
        false,
        busy,
        move || cancel(),
        body,
    )
}

pub(super) struct Warning {
    pub eyebrow: String,
    pub title: String,
    pub description: String,
    pub detail: String,
}

pub(super) fn alert(
    warning: Warning,
    busy: impl Fn() -> bool + Copy + 'static,
    cancel: impl Fn() + 'static,
    buttons: impl IntoElement,
) -> impl IntoElement {
    let title = warning.title;
    let label = title.clone();
    let marker = view()
        .size(px(32.))
        .flex_shrink_0()
        .rounded(px(10.))
        .items_center()
        .justify_center()
        .bg(|| rgb(palette().warning_fill))
        .child(
            text("!")
                .text_size(px(16.))
                .font_weight(FontWeight::BOLD)
                .text_color(|| rgb(palette().inverse)),
        );
    let copy = view()
        .min_w(px(0.))
        .gap(px(8.))
        .style_with(|s| {
            if window().width.0 > 384. {
                s.flex_1()
            } else {
                s
            }
        })
        .child(eyebrow(warning.eyebrow))
        .child(
            text(title)
                .text_size(px(18.))
                .line_height(px(22.))
                .font_weight(FontWeight::BOLD),
        )
        .child(paragraph(move || warning.description.clone()))
        .child(paragraph(move || warning.detail.clone()));
    let content = scroll().min_h(px(0.)).flex_shrink(1.).child(
        view()
            .p(inset)
            .gap(px(24.))
            .child(
                view()
                    .style_with(|s| {
                        if window().width.0 > 384. {
                            s.flex_row()
                        } else {
                            s
                        }
                    })
                    .gap(px(16.))
                    .child(marker)
                    .child(copy),
            )
            .child(buttons),
    );
    modal(move || label.clone(), 512., true, busy, cancel, content)
}

pub(crate) fn recovery(
    path: std::path::PathBuf,
    busy: Signal<bool>,
    status: Signal<String>,
    cancel: impl Fn() + Copy + 'static,
    recover: impl Fn() + 'static,
    open_saved: impl Fn() + 'static,
) -> impl IntoElement {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let warning = Warning {
        eyebrow: message("Project recovery"),
        title: message("Recover unsaved project?"),
        description: crate::i18n::formatted(
            "A newer working copy contains unsaved changes to {name}.",
            &[("name", name.into_owned())],
        ),
        detail: message(
            "Recover it, open the last saved archive, or cancel without changing either copy.",
        ),
    };
    let body = view()
        .gap(px(12.))
        .child(when(
            move || !status.with(String::is_empty),
            move || {
                text(move || status.get())
                    .text_size(px(14.))
                    .text_color(|| rgb(palette().danger))
            },
        ))
        .child(
            actions()
                .disabled(move || busy.get())
                .child(alert_action(
                    message("Recover working copy"),
                    DialogTone::Primary,
                    recover,
                ))
                .child(alert_action(
                    message("Open last saved"),
                    DialogTone::Secondary,
                    open_saved,
                ))
                .child(alert_action(
                    message("Cancel"),
                    DialogTone::Secondary,
                    cancel,
                )),
        );
    alert(warning, move || busy.get(), cancel, body)
}
