use super::{action, benchmark, effect_graph};
use crate::{
    audio::AudioSession,
    i18n::{caption, message},
};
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
        let anchor = element_ref();
        spawn(async move {
            timer(std::time::Duration::from_millis(10)).await;
            anchor.focus();
        });
        let (title,width,body)=match page{
            Page::Benchmark=>("Audio performance benchmark",880f32,benchmark.panel().into_element()),
            Page::Graph=>("Effect chain graph",1120.,effect_graph::panel(audio.clone()).into_element()),
            Page::About=>("About Heron",420.,view().gap(px(12.)).items_center().p(px(25.)).child(brand::logo(56.)).child(text("Heron").text_size(px(26.)).font_weight(FontWeight::BOLD)).child(text(concat!("Heron ",env!("CARGO_PKG_VERSION")))).child(caption("A free, open-source workspace for recording, arranging, and mixing music on Windows, macOS, and Linux.")).into_element())
        };
        let running = benchmark.running;
        let close = move || {
            if !running.get_untracked() {
                open.set(None)
            }
        };
        Some(
            view()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w_full()
                .h_full()
                .bg(rgba(0x12141a65))
                .items_center()
                .justify_center()
                .focusable(true)
                .element_ref(&anchor)
                .on_key_down(move |e: &KeyEvent| {
                    if e.key.as_ref() == "Escape" {
                        close()
                    }
                })
                .child(
                    view()
                        .w(move || px(width.min((window().width.0 - 32.).max(1.))))
                        .max_h(move || px((window().height.0 - 32.).max(1.)))
                        .min_h(px(0.))
                        .rounded(px(12.))
                        .overflow_hidden()
                        .shadow_lg()
                        .bg(|| rgb(palette().surface))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(16.))
                                .px(px(24.))
                                .py(px(16.))
                                .border_b_1()
                                .border_color(|| rgb(palette().border))
                                .child(
                                    text(move || message(title))
                                        .text_size(px(20.))
                                        .font_weight(FontWeight::BOLD),
                                )
                                .child(
                                    view()
                                        .disabled(move || running.get())
                                        .child(action("Close", close)),
                                ),
                        )
                        .child(if page == Page::Graph {
                            body
                        } else {
                            scroll().min_h(px(0.)).child(body).into_element()
                        }),
                ),
        )
    })
}
