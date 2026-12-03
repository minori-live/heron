use super::*;
use heron_native_ui::icons::{Icon, glyph};
use nsh_core::element::ImageSrc;

fn symbol(shape: &str, color: u32, size: f32) -> impl IntoElement {
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#{color:06x}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{shape}</svg>"##
    );
    svg(ImageSrc::svg_markup(&data)).w(px(size)).h(px(size))
}

pub(super) fn save_icon() -> impl IntoElement {
    dynamic(|| {
        symbol(
            r#"<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h12l4 4v12a2 2 0 0 1-2 2Z"/><path d="M7 3v6h9V3M7 21v-8h10v8"/>"#,
            palette().canvas,
            13.,
        )
    })
}

pub(super) fn eyebrow(label: &'static str, accent: bool) -> impl IntoElement {
    text(move || message(label).to_uppercase())
        .text_size(px(8.))
        .font_weight(FontWeight::BOLD)
        .text_color(move || {
            rgb(if accent {
                palette().accent
            } else {
                palette().subtle
            })
        })
}

fn mobile() -> bool {
    window().width.0 <= 640.
}

fn category(name: &'static str, icon: Option<Icon>, active: bool) -> impl IntoElement {
    let ink = move || {
        if active {
            palette().text
        } else {
            palette().faint
        }
    };
    button()
        .h(px(35.))
        .px(px(10.))
        .rounded(px(9.))
        .disabled(!active)
        .selected(active)
        .accessibility_label(message(name))
        .bg(move || {
            rgb(if active {
                palette().daw_raised
            } else {
                palette().daw_panel
            })
        })
        .style_with(move |s| {
            if active {
                s.border_1().border_color(rgb(palette().border))
            } else {
                s
            }
        })
        .child(
            view()
                .flex_row()
                .w_full()
                .gap(px(9.))
                .items_center()
                .child(dynamic(move || {
                    if let Some(icon) = icon {
                        glyph(icon, 16., ink()).into_element()
                    } else {
                        symbol(
                            r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
                            ink(),
                            16.,
                        )
                        .into_element()
                    }
                }))
                .child(
                    text(move || message(name))
                        .flex_1()
                        .text_size(px(10.))
                        .text_color(move || rgb(ink()))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child((!active).then(|| {
                    text(|| message("Soon").to_uppercase())
                        .text_size(px(7.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(|| rgb(palette().faint))
                })),
        )
}

pub(super) fn categories() -> impl IntoElement {
    view()
        .flex_shrink_0()
        .min_h(px(0.))
        .bg(|| rgb(palette().daw_panel))
        .border_color(|| rgb(palette().border))
        .style_with(|s| {
            if mobile() {
                s.w_full().p(px(6.)).border_b_1()
            } else {
                s.w(px(if window().width.0 <= 1120. {
                    150.
                } else {
                    174.
                }))
                .border_r_1()
                .px(px(11.))
                .py(px(24.))
            }
        })
        .child(when(|| !mobile(), || eyebrow("Settings", false)))
        .child(
            view()
                .gap(px(3.))
                .style_with(|s| {
                    if mobile() {
                        s.flex_row()
                    } else {
                        s.mt(px(10.))
                    }
                })
                .child(category("Project", Some(Icon::Folder), true))
                .child(category("Timing", None, false))
                .child(category("Media", Some(Icon::FileHeadphone), false))
                .child(category("Musical", Some(Icon::EighthNote), false)),
        )
        .child(when(
            || !mobile(),
            || {
                text(format!("HERON / BUILD {}", env!("CARGO_PKG_VERSION")))
                    .text_size(px(8.))
                    .mt(px(20.))
                    .ml(px(8.))
                    .text_color(|| rgb(palette().subtle))
                    .font_weight(FontWeight::BOLD)
            },
        ))
}

pub(super) fn pages() -> impl IntoElement {
    view()
        .flex_shrink_0()
        .bg(|| rgb(palette().daw_surface))
        .border_color(|| rgb(palette().border))
        .style_with(|s| {
            if mobile() {
                s.w_full().p(px(6.)).border_b_1()
            } else {
                s.w(px(if window().width.0 <= 1120. {
                    174.
                } else {
                    194.
                }))
                .border_r_1()
                .px(px(11.))
                .py(px(24.))
            }
        })
        .child(when(
            || !mobile(),
            || {
                view()
                    .px(px(9.))
                    .pt(px(10.))
                    .gap(px(8.))
                    .mb(px(17.))
                    .child(eyebrow("Project", true))
                    .child(
                        text(|| message("Session definition"))
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD),
                    )
            },
        ))
        .child(
            button()
                .min_h(px(46.))
                .w_full()
                .rounded(px(9.))
                .border_1()
                .border_color(|| rgb(palette().border))
                .bg(|| rgb(palette().daw_raised))
                .px(px(10.))
                .justify_center()
                .selected(true)
                .accessibility_label(message("General"))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(9.))
                        .w_full()
                        .child(dynamic(|| {
                            glyph(Icon::SlidersHorizontal, 16., palette().text)
                        }))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(4.))
                                .child(
                                    text(|| message("General"))
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::BOLD),
                                )
                                .child(
                                    text(|| message("Identity and session format"))
                                        .text_size(px(8.))
                                        .text_color(|| rgb(palette().muted)),
                                ),
                        ),
                ),
        )
}
