use super::{benchmark, dialog, effect_graph};
use crate::{
    audio::AudioSession,
    i18n::{caption, message},
};
use heron_native_ui::{brand, feedback, motion, palette};
use nsh_core::element::{ImageSrc, svg};
use nsh_core::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Benchmark,
    Graph,
    About,
}
pub(super) fn overlay(open: Signal<Option<Page>>, audio: Arc<AudioSession>) -> impl IntoElement {
    let benchmark = benchmark::Benchmark::new(audio.clone());
    dynamic(move || {
        let page = open.get()?;
        let (title, description, width, body) = match page {
            Page::Benchmark => (
                "Audio performance benchmark",
                "Measure DSP deadline stability and the local native bridge.",
                896.,
                benchmark.panel().into_element(),
            ),
            Page::Graph => {
                return Some(
                    effect_graph::overlay(audio.clone(), move || open.set(None)).into_element(),
                );
            }
            Page::About => ("About Heron Studio", "", 448., about().into_element()),
        };
        let running = benchmark.running;
        Some(
            dialog::form(
                dialog::Header {
                    title: move || message(title),
                    category: "",
                    description: message(description),
                },
                width,
                move || running.get(),
                move || open.set(None),
                body,
                None,
            )
            .into_element(),
        )
    })
}

fn about() -> impl IntoElement {
    let platform = if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    };
    let panel = || {
        view()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .border_color(|| rgb(palette().border))
            .bg(|| rgb(palette().raised))
    };
    let accented = || {
        panel()
            .border_l(px(3.))
            .border_l_color(|| rgb(palette().action))
            .p(px(16.))
            .flex_row()
            .items_center()
            .gap(px(16.))
    };
    let mut info = panel();
    for (label, value) in [
        ("Version", concat!("v", env!("CARGO_PKG_VERSION"))),
        ("Platform", platform),
        ("License", "GPL-3.0-only"),
    ] {
        info = info.child(
            view()
                .flex_row()
                .items_center()
                .min_h(px(42.))
                .px(px(16.))
                .style_with(move |s| {
                    if label == "Version" {
                        s
                    } else {
                        s.border_t_1().border_color(rgb(palette().border))
                    }
                })
                .child(
                    caption(label)
                        .w(relative(0.4))
                        .text_size(px(12.))
                        .text_color(|| rgb(palette().muted)),
                )
                .child(
                    text(value)
                        .font_family("Cascadia Mono")
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        );
    }
    let mut body = view()
        .gap(px(20.))
        .child(
            accented()
                .min_h(px(120.))
                .justify_center()
                .gap(px(22.))
                .child(brand::logo(48.))
                .child(
                    text("Heron")
                        .text_size(px(30.))
                        .font_weight(FontWeight::BOLD),
                ),
        )
        .child(info);
    let logos = [
        (
            "VST® 3 compatibility",
            "VST is a registered trademark of Steinberg Media Technologies GmbH.",
            if dark() {
                include_str!("../../../../assets/branding/VST_Compatible_Logo_Steinberg.svg")
            } else {
                include_str!(
                    "../../../../assets/branding/VST_Compatible_Logo_Steinberg_negative.svg"
                )
            },
            68.,
            44.,
        ),
        #[cfg(windows)]
        (
            "ASIO® compatibility",
            "ASIO is a registered trademark of Steinberg Media Technologies GmbH.",
            include_str!("../../../../assets/branding/ASIO_Compatible_Logo_Steinberg.svg"),
            91.,
            58.,
        ),
    ];
    for (title, legal, logo, w, h) in logos {
        body = body.child(
            accented()
                .child(
                    svg(ImageSrc::svg_markup(logo))
                        .w(px(w))
                        .h(px(h))
                        .style_with(move |s| {
                            if title == "ASIO® compatibility" {
                                s.bg(rgb(0x101114))
                            } else {
                                s
                            }
                        }),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(6.))
                        .child(
                            caption(title)
                                .text_size(px(14.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(
                            text(legal)
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(|| rgb(palette().muted)),
                        ),
                ),
        );
    }
    let expanded = signal(false);
    let notices = panel()
        .child(
            feedback::ghost(nsh_base::button())
                .px(px(16.))
                .min_h(px(50.))
                .flex_row()
                .gap(px(5.))
                .items_center()
                .accessibility_label(message("Third-party notices"))
                .expanded(move || Some(expanded.get()))
                .on_press(move || expanded.update(|v| *v = !*v))
                .child(
                    text("▸")
                        .text_size(px(12.))
                        .style_with(motion::fast)
                        .rotate(move || {
                            nsh_core::element::deg(if expanded.get() { 90. } else { 0. })
                        }),
                )
                .child(
                    caption("Third-party notices")
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
        .child(when(
            move || expanded.get(),
            || {
                scroll().max_h(px(256.)).child(
                    view().p(px(16.)).child(
                        text(include_str!("../../../../THIRD_PARTY_NOTICES.txt"))
                            .font_family("Cascadia Mono")
                            .text_size(px(12.))
                            .line_height(px(18.)),
                    ),
                )
            },
        ));
    let mut links = view().flex_row().gap(px(8.));
    for (label, url) in [
        ("Project on GitHub", "https://github.com/minori-live/heron"),
        ("User manual", "https://heron.minori.live/manual/"),
    ] {
        links = links.child(
            feedback::secondary(nsh_base::button())
                .flex_1()
                .min_h(px(40.))
                .flex_row()
                .items_center()
                .px(px(12.))
                .rounded(px(20.))
                .bg(|| rgb(palette().raised))
                .border_1()
                .border_color(|| rgb(palette().border))
                .accessibility_label(message(label))
                .on_press(move || {
                    spawn(async move {
                        let _ = nsh_core::element::open_url(url).await;
                    });
                })
                .child(
                    caption(label)
                        .flex_1()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text("↗")
                        .text_size(px(13.))
                        .text_color(|| rgb(palette().accent)),
                ),
        );
    }
    body.child(notices).child(links)
}
