use super::{Viewport, message};
use heron_native_ui::{motion, palette};
use nsh_base::{SliderValue, button, slider};
use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
};

pub(super) fn toolbar(v: Viewport) -> impl IntoElement {
    let p = palette();
    let stripes = view().w(px(13.)).gap(px(2.)).child(
        [p.tempo_lane, p.meter_lane, p.key_lane]
            .map(|tint| view().h(px(2.)).rounded(px(1.)).bg(rgb(tint))),
    );
    view()
        .flex_shrink_0()
        .h(px(43.))
        .flex_row()
        .items_center()
        .px(px(14.))
        .pl(px(15.))
        .gap(px(12.))
        .bg(rgb(p.surface))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(
            button()
                .h(px(27.))
                .px(px(9.))
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .style_with(motion::fast)
                .hover(move |s| s.bg(rgb(p.hover)))
                .active(|s| s.opacity(0.8))
                .app_class("focus-visible:outline-2")
                .selected(move || v.globals.get())
                .bg(move || {
                    if v.globals.get() {
                        rgba(p.action << 8 | 51)
                    } else {
                        rgb(p.raised)
                    }
                })
                .accessibility_label(message("Global Tracks"))
                .on_press(move || v.toggle_globals())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.))
                        .child(stripes)
                        .child(
                            text(message("Global Tracks"))
                                .font_family("Cascadia Mono")
                                .text_size(px(8.))
                                .text_color(rgb(p.action)),
                        ),
                ),
        )
        .child(view().flex_1())
        .child(scale("Time scale", Zoom::Time, v.quarter, 12.5, 800., 50.))
        .child(scale(
            "Track height",
            Zoom::Height,
            v.height,
            72.,
            320.,
            104.,
        ))
        .child(scale(
            "Waveform amplitude",
            Zoom::Wave,
            v.amplitude,
            0.5,
            8.,
            1.,
        ))
}
#[derive(Clone, Copy)]
enum Zoom {
    Time,
    Height,
    Wave,
}
impl Zoom {
    fn icon(self) -> impl IntoElement {
        let path = match self {
            Self::Time => "M1.5 10.5h15M3 4v6.5m4-4v4m4-4v4m4-6.5v6.5",
            Self::Height => {
                "M2 2.5h14v3H2zm0 6h14v3H2zM9 1v3m0 6v3M7.5 2.5 9 1l1.5 1.5M7.5 11.5 9 13l1.5-1.5"
            }
            Self::Wave => "M1 7h2l1.5-3 2.2 6 2-8 2.3 10 2-7 1.5 2H17",
        };
        let color = palette().subtle;
        svg(ImageSrc::svg_markup(&format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 14"><path d="{path}" fill="none" stroke="#{color:06x}" stroke-linecap="round" stroke-linejoin="round"/></svg>"##))).w(px(18.)).h(px(14.))
    }
    fn value_at(self, percent: f64, min: f64, max: f64) -> f64 {
        match self {
            Self::Height => (min + (max - min) * percent / 100.).round(),
            _ => min * (max / min).powf(percent / 100.),
        }
    }
    fn percent(self, value: f64, min: f64, max: f64) -> f64 {
        100. * match self {
            Self::Height => (value - min) / (max - min),
            _ => (value / min).ln() / (max / min).ln(),
        }
    }
}
fn scale(
    label: &'static str,
    kind: Zoom,
    value: Signal<f32>,
    min: f64,
    max: f64,
    reset: f32,
) -> impl IntoElement {
    let p = palette();
    let control_w = || px(((window().width.0 - 630.) / 3.).clamp(82., 195.));
    let track = format!("h-[3px] rounded-full bg-[#{:06x}]", p.border);
    let fill = format!("h-[3px] rounded-full bg-[#{:06x}]", p.action);
    let thumb = format!(
        "w-[7px] h-[13px] rounded-[2px] border bg-[#{:06x}] border-[#{:06x}]",
        p.raised, p.border
    );
    view()
        .w(control_w)
        .flex_row()
        .gap(px(8.))
        .items_center()
        .child(kind.icon())
        .child(
            slider()
                .flex_1()
                .min_w(px(0.))
                .h(px(14.))
                .cursor(Cursor::ColResize)
                .style_with(motion::fast)
                .hover(|s| s.bg(rgba(0xffffff0c)))
                .focus_within(move |s| s.bg(rgba((p.focus << 8) | 36)))
                .accessibility_label(message(label))
                .min(0.)
                .max(100.)
                .step(1.)
                .value(move || {
                    Some(SliderValue::Single(kind.percent(
                        value.get().into(),
                        min,
                        max,
                    )))
                })
                .track_class(track)
                .range_class(fill)
                .thumb_class(thumb)
                .on_change(move |v: &SliderValue| {
                    if let SliderValue::Single(n) = v {
                        value.set(kind.value_at(*n, min, max) as f32)
                    }
                }),
        )
        .child(
            button()
                .w(px(32.))
                .h(px(24.))
                .items_center()
                .justify_center()
                .bg(rgb(p.surface))
                .rounded(px(4.))
                .cursor_pointer()
                .style_with(motion::fast)
                .hover(move |s| s.bg(rgb(p.hover)))
                .active(|s| s.opacity(0.8))
                .app_class("focus-visible:outline-2")
                .accessibility_label(format!("{} · {}", message("Reset"), message(label)))
                .on_press(move || value.set(reset))
                .child(
                    text("↺")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(14.))
                        .text_color(rgb(p.subtle)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::Zoom;

    #[test]
    fn arrangement_scales_match_their_reset_thumb_positions() {
        for (kind, min, max, position, expected) in [
            (Zoom::Time, 12.5, 800., 100. / 3., 50.),
            (Zoom::Wave, 0.5, 8., 25., 1.),
            (Zoom::Height, 72., 320., 100. * 32. / 248., 104.),
        ] {
            assert!((kind.value_at(position, min, max) - expected).abs() < 1e-6);
            assert!((kind.percent(expected, min, max) - position).abs() < 1e-6);
        }
    }
}
