use super::chart::{Axes, chart};
use nsh_base::button;
use nsh_core::prelude::*;

pub(super) fn tabs(
    page: Signal<usize>,
    compare: Signal<bool>,
    active: Signal<usize>,
) -> impl IntoElement {
    let p = heron_native_ui::palette();
    let mut nav = view()
        .flex_row()
        .px(px(12.))
        .h(px(40.))
        .bg(rgb(p.workspace))
        .border_b_1()
        .border_color(rgb(p.border));
    for (i, name) in [
        "Linear",
        "Harmonics",
        "Distortion",
        "Oscilloscope",
        "Dynamics",
        "Hammerstein",
        "Performance",
    ]
    .into_iter()
    .enumerate()
    {
        nav = nav.child(
            button()
                .h_full()
                .px(px(12.))
                .rounded(px(5.))
                .bg(rgba(0))
                .justify_center()
                .style_with(move |v| {
                    if page.get() == i {
                        v.border_b_1().border_color(rgb(p.action))
                    } else {
                        v
                    }
                })
                .on_press(move || page.set(i))
                .child(
                    text(crate::i18n::message(name))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || rgb(if page.get() == i { p.text } else { p.muted })),
                ),
        );
    }
    scroll()
        .bg(rgb(p.workspace))
        .border_b_1()
        .border_color(rgb(p.border))
        .horizontal()
        .h(px(40.))
        .flex_shrink_0()
        .child(nav.child(when(
            move || compare.get(),
            move || {
                view()
                    .flex_row()
                    .gap(px(6.))
                    .items_center()
                    .child(text(crate::i18n::message("Show")).text_size(px(10.)))
                    .child(super::controls::segment(
                        &["Chain A", "Chain B", "Difference", "Parallel"],
                        move || active.get(),
                        move |i| active.set(i),
                    ))
            },
        )))
}
pub(super) fn empty(
    page: usize,
    running: bool,
    s: &super::PluginAnalysisSettings,
) -> impl IntoElement + use<> {
    let axes = match page {
        0 => Axes {
            title: "Frequency response",
            x: "Hz",
            y: "dB",
            horizontal: (s.start_hz, s.end_hz),
            vertical: (-6., 6.),
            logarithmic: true,
        },
        1 => Axes {
            title: "Sweep spectrum",
            x: "s",
            y: "Hz",
            horizontal: (0., s.sweep_seconds),
            vertical: (s.start_hz, s.end_hz),
            logarithmic: false,
        },
        2 => Axes {
            title: "THD",
            x: "Hz",
            y: "dBFS",
            horizontal: (s.start_hz, s.end_hz),
            vertical: (-160., 12.),
            logarithmic: true,
        },
        3 => Axes {
            title: "Oscilloscope",
            x: "ms",
            y: "FS",
            horizontal: (0., 10.),
            vertical: (-1., 1.),
            logarithmic: false,
        },
        4 => Axes {
            title: "Static transfer",
            x: "dBFS",
            y: "dBFS",
            horizontal: (s.ramp_start_dbfs, s.ramp_end_dbfs),
            vertical: (s.ramp_start_dbfs, s.ramp_end_dbfs),
            logarithmic: false,
        },
        5 => Axes {
            title: "Nonlinearity",
            x: "FS",
            y: "FS",
            horizontal: (-1., 1.),
            vertical: (-1., 1.),
            logarithmic: false,
        },
        _ => Axes {
            title: "Block performance",
            x: "smp",
            y: "µs",
            horizontal: (64., 1024.),
            vertical: (0., 100.),
            logarithmic: false,
        },
    };
    chart(axes, vec![], Some(running))
}
