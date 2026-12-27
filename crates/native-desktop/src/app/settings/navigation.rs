//! Shared two-level preferences navigator. The project has one enabled page.
use super::{CATEGORIES, PAGES, Page, eyebrow, info};
use crate::{
    i18n::{formatted, message},
    studio::Tab,
};
use heron_native_ui::{
    feedback,
    icons::{Icon, glyph},
    motion, palette,
};
use nsh_base::button;
use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
};

fn mobile() -> bool {
    window().width.0 <= 640.
}

pub(super) fn header(
    project: bool,
    tab: Signal<Tab>,
    live: Signal<bool>,
    actions: impl IntoElement,
) -> impl IntoElement {
    let (scope, label) = if project {
        ("Heron / Project", "Project settings")
    } else {
        ("Heron / System", "System settings")
    };
    view()
        .min_h(px(60.))
        .flex_shrink_0()
        .style_with(|s| {
            if mobile() {
                s.p(px(8.)).flex_wrap()
            } else {
                s.px(px(18.))
            }
        })
        .flex_row()
        .items_center()
        .gap(px(13.))
        .bg(|| rgb(palette().daw_surface))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .child(
            view().w(px(36.)).child(
                feedback::secondary(button())
                    .w(px(32.))
                    .h(px(24.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(|| rgb(palette().border))
                    .bg(|| rgb(palette().daw_raised))
                    .items_center()
                    .justify_center()
                    .accessibility_label(message(if live.get_untracked() {
                        "Back to Live"
                    } else {
                        "Back to studio"
                    }))
                    .on_press(move || tab.set(Tab::Arrange))
                    .child(dynamic(|| glyph(Icon::ArrowLeft, 16., palette().daw_text))),
            ),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(120.))
                .pt(px(8.))
                .gap(px(7.))
                .child(eyebrow(scope, true))
                .child(
                    text(move || message(label))
                        .text_size(px(15.))
                        .letter_spacing(px(-0.3))
                        .line_height(px(18.))
                        .font_weight(FontWeight(750)),
                ),
        )
        .child(actions)
}

fn navigation_item(
    label: &'static str,
    icon: Option<Icon>,
    description: Option<&'static str>,
    selected: impl Fn() -> bool + Copy + 'static,
    disabled: bool,
    select: impl Fn() + 'static,
) -> AnyElement {
    let secondary = description.is_some();
    let ink = move || {
        if selected() {
            palette().daw_text
        } else {
            palette().muted
        }
    };
    button()
        .group()
        .flex_shrink_0()
        .min_h(px(if secondary { 47. } else { 34. }))
        .p(px(if secondary { 10. } else { 9. }))
        .rounded(px(10.))
        .justify_center()
        .disabled(disabled)
        .selected(selected)
        .border_1()
        .border_color(rgba(0))
        .style_with(motion::fast)
        .focus_visible(feedback::focus_ring)
        .disabled_style(|s| s.opacity(0.55))
        .style_with(move |s| {
            if selected() {
                s.bg(rgb(palette().daw_raised))
                    .border_color(rgb(palette().border))
                    .shadow_sm()
            } else {
                s
            }
        })
        .hover(move |s| s.style_when(move || !disabled && !selected(), |s| s.bg(feedback::fill)))
        .active(move |s| {
            s.style_when(
                move || !disabled && !selected(),
                |s| s.bg(|| rgb(palette().daw_hover)),
            )
        })
        .accessibility_label(message(label))
        .on_press(select)
        .child(
            view()
                .flex_row()
                .gap(px(8.))
                .items_center()
                .child(dynamic(move || match icon {
                    Some(Icon::Folder) => project_icon(ink()).into_element(),
                    Some(icon) => glyph(icon, 16., ink()).into_element(),
                    None => clock_icon(ink()).into_element(),
                }))
                .child(
                    view()
                        .gap(px(4.))
                        .min_w(px(0.))
                        .style_with(move |s| {
                            if !mobile() {
                                s.flex_1()
                            } else if secondary {
                                s.max_w(px(150.))
                            } else {
                                s
                            }
                        })
                        .child(
                            text(move || message(label))
                                .text_size(px(9.))
                                .style_with(move |s| {
                                    s.font_weight(if secondary || selected() {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                })
                                .text_color(move || rgb(ink()))
                                .style_with(motion::fast)
                                .group_hover(move |s| {
                                    s.style_when(!disabled, |s| {
                                        s.text_color(|| rgb(palette().daw_text))
                                    })
                                }),
                        )
                        .child(description.map(|hint| {
                            text(move || message(hint))
                                .text_size(px(7.))
                                .line_height(px(9.5))
                                .text_color(|| rgb(palette().muted))
                        })),
                )
                .child(disabled.then(|| {
                    text(|| message("Soon").to_uppercase())
                        .text_size(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(|| rgb(palette().subtle))
                })),
        )
        .into_element()
}

fn rail(secondary: bool, list: impl IntoElement, horizontal: bool) -> impl IntoElement {
    let panel = scroll()
        .flex_shrink_0()
        .min_h(px(0.))
        .bg(move || {
            rgb(if secondary {
                palette().daw_surface
            } else {
                palette().daw_panel
            })
        })
        .border_color(|| rgb(palette().border));
    if horizontal {
        panel
            .horizontal()
            .w_full()
            .h(px(if secondary { 70. } else { 52. }))
            .child(view().p(px(8.)).child(list))
    } else {
        panel
            .w(move || {
                px(match (secondary, window().width.0 < 1120.) {
                    (false, false) => 174.,
                    (true, false) => 194.,
                    (false, true) => 150.,
                    (true, true) => 174.,
                })
            })
            .border_r_1()
            .child(view().py(px(24.)).px(px(11.)).child(list))
    }
}

fn categories(page: Signal<Page>, project: bool) -> impl IntoElement {
    let horizontal = computed(mobile);
    dynamic(move || {
        let horizontal = horizontal.get();
        let mut links = view().gap(px(3.));
        if horizontal {
            links = links.flex_row();
        }
        for (i, (label, _, icon, first)) in CATEGORIES.into_iter().enumerate() {
            if (first == Page::Project) != project {
                continue;
            }
            links = links.child(navigation_item(
                label,
                Some(icon),
                None,
                move || info(page.get()).1 == i,
                false,
                move || page.set(first),
            ));
        }
        if project {
            for (label, icon) in [
                ("Timing", None),
                ("Media", Some(Icon::FileHeadphone)),
                ("Musical", Some(Icon::EighthNote)),
            ] {
                links = links.child(navigation_item(label, icon, None, || false, true, || {}));
            }
        }
        let list = if horizontal {
            links
        } else {
            view()
                .child(eyebrow("Settings", false))
                .child(links.mt(px(12.)))
                .child(
                    text(|| {
                        formatted(
                            "Heron / build {version}",
                            &[("version", env!("CARGO_PKG_VERSION").to_owned())],
                        )
                        .to_uppercase()
                    })
                    .mt(px(20.))
                    .mx(px(8.))
                    .text_size(px(7.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(|| rgb(palette().subtle)),
                )
        };
        rail(false, list, horizontal)
    })
}

fn pages(page: Signal<Page>) -> impl IntoElement {
    let category = computed(move || info(page.get()).1);
    let horizontal = computed(mobile);
    dynamic(move || {
        let i = category.get();
        let horizontal = horizontal.get();
        let (label, description, icon, _) = CATEGORIES[i];
        let mut links = view().gap(px(5.));
        if horizontal {
            links = links.flex_row();
        }
        for (id, _, name, hint) in PAGES.into_iter().filter(|(_, parent, _, _)| *parent == i) {
            let icon = match id {
                Page::Devices => Icon::Cable,
                Page::Recording => Icon::CircleDot,
                Page::MidiControls | Page::Project => Icon::SlidersHorizontal,
                Page::Mixer => Icon::Gauge,
                _ => icon,
            };
            links = links.child(navigation_item(
                name,
                Some(icon),
                Some(hint),
                move || page.get() == id,
                false,
                move || page.set(id),
            ));
        }
        let list = if horizontal {
            links
        } else {
            view()
                .child(
                    view()
                        .mx(px(9.))
                        .pt(px(10.))
                        .mb(px(20.))
                        .gap(px(9.))
                        .child(eyebrow(label, true))
                        .child(
                            text(move || message(description))
                                .text_size(px(13.))
                                .font_weight(FontWeight(750)),
                        ),
                )
                .child(links)
        };
        rail(true, list, horizontal)
    })
}

pub(super) fn layout(page: Signal<Page>, content: impl IntoElement) -> impl IntoElement {
    let viewport = signal(0.);
    let extent = signal(0.);
    // The built-in bar overlays its viewport. Reserve its width only when
    // scrolling is possible, so the project form keeps the full column.
    let body = scroll()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .scrollbar(heron_native_ui::vertical_scrollbar())
        .on_layout(move |b: &Bounds<Points>| viewport.set(b.size.height.0))
        .child(
            view()
                .pr(move || {
                    px(if extent.get() > viewport.get() {
                        16.
                    } else {
                        0.
                    })
                })
                .on_layout(move |b: &Bounds<Points>| extent.set(b.size.height.0))
                .child(content),
        );
    view()
        .flex_1()
        .min_h(px(0.))
        .style_with(|s| if mobile() { s } else { s.flex_row() })
        .child(categories(page, page.get_untracked() == Page::Project))
        .child(pages(page))
        .child(body)
}

fn project_icon(ink: u32) -> impl IntoElement {
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#{ink:06x}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2v3"/><circle cx="18" cy="18" r="3"/><path d="M18 13v2m0 6v2m-4.33-7.5 1.73 1m5.2 3 1.73 1m-8.66 0 1.73-1m5.2-3 1.73-1"/></svg>"##
    );
    svg(ImageSrc::svg_markup(&data)).w(px(16.)).h(px(16.))
}

fn clock_icon(ink: u32) -> impl IntoElement {
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#{ink:06x}" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg>"##
    );
    svg(ImageSrc::svg_markup(&data)).w(px(16.)).h(px(16.))
}
