use crate::i18n::message;
use heron_native_ui::palette;
use nsh_core::prelude::*;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Series {
    pub name: String,
    pub points: Rc<Vec<(f64, f64)>>,
    pub ink: u32,
    pub dashed: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Axes {
    pub title: &'static str,
    pub x: &'static str,
    pub y: &'static str,
    pub horizontal: (f64, f64),
    pub vertical: (f64, f64),
    pub logarithmic: bool,
}

fn label(value: f64, unit: &str) -> String {
    if unit == "Hz" && value >= 1000. {
        format!("{} kHz", (value / 10.).round() / 100.)
    } else {
        format!("{} {unit}", (value * 100.).round() / 100.)
    }
}

pub(super) fn extent(series: &[Series], step: f64) -> (f64, f64) {
    let (lo, hi) = series
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.1))
        .filter(|v| v.is_finite())
        .fold((-step, step), |(lo, hi), v| (lo.min(v), hi.max(v)));
    ((lo / step).floor() * step, (hi / step).ceil() * step)
}

/// Both analyzer windows use the same margins, data coordinates and pointer readout.
pub(super) fn chart(axes: Axes, series: Vec<Series>, empty: Option<bool>) -> impl IntoElement {
    let p = palette();
    let bounds = signal((0f32, 0f32, 0f32, 0f32));
    let pointer = signal(None::<(f32, f32)>);
    let series = Rc::new(series);
    let hover_data = series.clone();
    let parametric = axes.title == "Oscilloscope" && axes.x == "FS";
    let (xl, xh) = axes.horizontal;
    let x0 = if axes.logarithmic { xl.ln() } else { xl };
    let x1 = if axes.logarithmic { xh.ln() } else { xh };
    let scale = move |v: f64| ((if axes.logarithmic { v.ln() } else { v }) - x0) / (x1 - x0);
    let mut legend = view().flex_row().gap(px(12.)).items_center();
    for line in series.iter() {
        legend = legend.child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(view().w(px(14.)).h(px(2.)).bg(rgb(line.ink)))
                .child(
                    text(line.name.clone())
                        .text_size(px(10.))
                        .text_color(rgb(p.muted)),
                ),
        );
    }
    view()
        .relative()
        .flex_1()
        .min_h(px(60.))
        .w_full()
        .overflow_hidden()
        .bg(rgb(p.workspace))
        .on_layout(move |b: &Bounds<Points>| {
            let frame = (b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0);
            if frame != bounds.get_untracked() {
                bounds.set(frame);
            }
        })
        .on_mouse_move(move |event: &MouseEvent| {
            pointer.set(Some((event.position.x.0, event.position.y.0)));
        })
        .on_mouse_leave(move |_: &MouseEvent| pointer.set(None))
        .child(
            view()
                .absolute()
                .top(px(15.))
                .left(px(64.))
                .right(px(22.))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(message(axes.title))
                        .text_size(px(13.))
                        .font_weight(FontWeight::BOLD),
                )
                .child(legend),
        )
        .child(dynamic(move || {
            let (_, _, width, height) = bounds.get();
            let w = (width - 118.).max(1.);
            let h = (height - 105.).max(1.);
            let (yl, yh) = axes.vertical;
            let mut labels = view().absolute().inset_0();
            let mut plot = Painter::new()
                .stroke_color(rgb(p.border))
                .line_width(1.)
                .begin_path();
            let mut ticks: Vec<f64> = if axes.logarithmic {
                vec![xl, 100., 1000., 10000., xh]
            } else {
                (0..=4)
                    .map(|i| xl + (xh - xl) * f64::from(i) / 4.)
                    .collect()
            };
            ticks.retain(|x| *x >= xl && *x <= xh);
            ticks.sort_by(f64::total_cmp);
            ticks.dedup();
            for tick in ticks {
                let x = scale(tick) as f32 * w;
                plot = plot.move_to(x, 0.).line_to(x, h);
                labels = labels.child(
                    view()
                        .absolute()
                        .top(px(61. + h))
                        .left(px(67. + x))
                        .w(px(58.))
                        .items_center()
                        .child(
                            text(label(tick, axes.x))
                                .font_family("Cascadia Mono")
                                .text_size(px(10.))
                                .text_color(rgb(p.muted)),
                        ),
                );
            }
            for i in 0..=6 {
                let y = h * i as f32 / 6.;
                plot = plot.move_to(0., y).line_to(w, y);
                labels = labels.child(
                    view()
                        .absolute()
                        .top(px(52. + y))
                        .left(px(3.))
                        .w(px(85.))
                        .items_end()
                        .child(
                            text(label(yh - (yh - yl) * f64::from(i) / 6., axes.y))
                                .font_family("Cascadia Mono")
                                .text_size(px(10.))
                                .text_color(rgb(p.muted)),
                        ),
                );
            }
            plot = plot.stroke();
            for line in series.iter() {
                if parametric {
                    let mut first = true;
                    plot = plot
                        .stroke_color(rgb(line.ink))
                        .line_width(1.5)
                        .begin_path();
                    for (i, &(x, y)) in line.points.iter().enumerate() {
                        if !x.is_finite() || !y.is_finite() || (line.dashed && i % 12 > 7) {
                            first = true;
                            continue;
                        }
                        let px = (scale(x).clamp(0., 1.) as f32) * w;
                        let py = (((yh - y) / (yh - yl)).clamp(0., 1.) as f32) * h;
                        plot = if first {
                            plot.move_to(px, py)
                        } else {
                            plot.line_to(px, py)
                        };
                        first = false;
                    }
                    plot = plot.stroke();
                    continue;
                }
                let mut columns = vec![None::<(f32, f32, f32)>; w.ceil() as usize + 1];
                for &(x, y) in line.points.iter() {
                    let f = scale(x);
                    if !(0.0..=1.0).contains(&f) || !y.is_finite() {
                        continue;
                    }
                    let y = (((yh - y) / (yh - yl)).clamp(0., 1.)) as f32 * h;
                    let c = columns[(f * w as f64).round() as usize].get_or_insert((y, y, y));
                    c.0 = c.0.min(y);
                    c.1 = c.1.max(y);
                    c.2 = y;
                }
                let mut start = true;
                plot = plot
                    .stroke_color(rgb(line.ink))
                    .line_width(1.5)
                    .begin_path();
                for (i, c) in columns.into_iter().enumerate() {
                    let Some((lo, hi, last)) = c else {
                        continue;
                    };
                    let x = i as f32;
                    if line.dashed && i % 8 > 4 {
                        start = true;
                        continue;
                    }
                    plot = if start {
                        plot.move_to(x, lo)
                    } else {
                        plot.line_to(x, lo)
                    };
                    plot = plot.line_to(x, hi).line_to(x, last);
                    start = false;
                }
                plot = plot.stroke();
            }
            labels
                .child(
                    view()
                        .absolute()
                        .left(px(96.))
                        .top(px(59.))
                        .child(canvas(plot).w(px(w + 1.)).h(px(h + 1.))),
                )
                .child(
                    view()
                        .absolute()
                        .left(px(2.))
                        .top(px(51. + h / 2.))
                        .w(px(32.))
                        .items_center()
                        .rotate(Radians(-std::f32::consts::FRAC_PI_2))
                        .child(text(axes.y).text_size(px(11.)).text_color(rgb(p.muted))),
                )
                .child(
                    view()
                        .absolute()
                        .left(px(96.))
                        .bottom(px(1.))
                        .w(px(w))
                        .items_center()
                        .child(text(axes.x).text_size(px(11.)).text_color(rgb(p.muted))),
                )
        }))
        .child(empty.map(|running| {
            view()
                .absolute()
                .inset_0()
                .pt(px(40.))
                .items_center()
                .justify_center()
                .child(
                    view()
                        .px(px(20.))
                        .py(px(17.))
                        .rounded(px(16.))
                        .shadow_md()
                        .bg(rgb(p.surface))
                        .gap(px(6.))
                        .items_center()
                        .child(
                            text(message(if running {
                                "Measuring…"
                            } else {
                                "No measurement yet"
                            }))
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD),
                        )
                        .child((!running).then(|| {
                            text(message("Analyze the chain to see results here."))
                                .text_size(px(10.))
                                .text_color(rgb(p.muted))
                        })),
                )
        }))
        .child(dynamic(move || {
            let (mx, my) = pointer.get()?;
            let (_, _, w, h) = bounds.get();
            if mx < 96. || my < 59. || mx > w - 22. || my > h - 46. {
                return None;
            }
            let frac = f64::from((mx - 96.) / (w - 118.).max(1.));
            let tx = x0 + frac * (x1 - x0);
            let tx = if axes.logarithmic { tx.exp() } else { tx };
            let mut tip = view()
                .absolute()
                .left(px((mx + 12.).min(w - 145.).max(0.)))
                .top(px((my + 12.).min(h - 72.).max(0.)))
                .p(px(8.))
                .rounded(px(5.))
                .shadow_md()
                .bg(rgb(p.surface));
            let mut any = false;
            for line in hover_data.iter() {
                let i = if parametric {
                    let ty = axes.vertical.1
                        - f64::from((my - 59.) / (h - 105.).max(1.))
                            * (axes.vertical.1 - axes.vertical.0);
                    line.points
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            let distance = |(px, py): (f64, f64)| {
                                ((px - tx) / (xh - xl)).powi(2)
                                    + ((py - ty) / (axes.vertical.1 - axes.vertical.0)).powi(2)
                            };
                            distance(**a).total_cmp(&distance(**b))
                        })
                        .map_or(0, |(i, _)| i)
                } else {
                    line.points.partition_point(|v| v.0 < tx)
                };
                let Some((x, y)) = line.points.get(i.min(line.points.len().saturating_sub(1)))
                else {
                    continue;
                };
                any = true;
                tip = tip.child(
                    text(format!(
                        "{}  {:.2} {}  {:.3} {}",
                        line.name, x, axes.x, y, axes.y
                    ))
                    .font_family("Cascadia Mono")
                    .text_size(px(10.)),
                );
            }
            any.then_some(tip)
        }))
}
