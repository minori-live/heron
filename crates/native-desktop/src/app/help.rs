use super::{benchmark, dialog, effect_graph};
use crate::{audio::AudioSession, i18n::caption};
use heron_native_ui::{brand, palette};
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
        let (title, width, body) = match page {
            Page::Benchmark => (
                "Audio performance benchmark",
                680.,
                benchmark.panel().into_element(),
            ),
            Page::Graph => {
                return Some(
                    effect_graph::overlay(audio.clone(), move || open.set(None)).into_element(),
                );
            }
            Page::About => ("About Heron", 420., about().into_element()),
        };
        let running = benchmark.running;
        Some(
            dialog::guarded(
                title,
                width,
                move || running.get(),
                move || open.set(None),
                body,
            )
            .into_element(),
        )
    })
}

fn about() -> impl IntoElement {
    view().gap(px(16.))
        .child(view().flex_row().items_center().gap(px(14.))
            .child(brand::logo(52.))
            .child(view().gap(px(2.))
                .child(text("Heron").text_size(px(24.)).font_weight(FontWeight::BOLD))
                .child(text(concat!("v",env!("CARGO_PKG_VERSION"))).text_size(px(12.)).text_color(||rgb(palette().muted)))))
        .child(caption("A free, open-source workspace for recording, arranging, and mixing music on Windows, macOS, and Linux.")
            .text_size(px(13.)).line_height(px(20.)).text_color(||rgb(palette().muted)))
}
