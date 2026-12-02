use super::plot::Plots;
use crate::app::action;
use nsh_core::prelude::*;
use std::rc::Rc;

const WIDTH: f32 = 480.;
const HEIGHT: f32 = 100.;
const COLORS: [u32; 7] = [
    0x85dccc, 0xffcd72, 0xc09ce8, 0x90acf0, 0xf78c83, 0xbbe688, 0xeeb0cf,
];

/// A column's range preserves narrow peaks in long spectra and waveforms.
fn graph(
    series: &[Vec<(f64, f64)>],
    xrange: (f64, f64),
    yrange: (f64, f64),
    logarithmic: bool,
) -> impl IntoElement + use<> {
    let scale = |v: f64| if logarithmic { v.ln() } else { v };
    let (x0, x1) = (scale(xrange.0), scale(xrange.1));
    let (y0, y1) = yrange;
    let mut p = Painter::new()
        .fill_color(rgb(0x17202a))
        .fill_rect(0., 0., WIDTH, HEIGHT);
    for (points, color) in series.iter().zip(COLORS.iter().cycle()) {
        let mut columns = vec![None::<(f32, f32, f32)>; WIDTH as usize];
        for &(x, y) in points {
            let pos = (scale(x) - x0) / (x1 - x0);
            if !(0. ..=1.).contains(&pos) || !y.is_finite() {
                continue;
            }
            let k = (pos * (WIDTH - 1.) as f64).round() as usize;
            let py = (1. - ((y - y0) / (y1 - y0)).clamp(0., 1.)) as f32 * HEIGHT;
            let column = columns[k].get_or_insert((py, py, py));
            column.0 = column.0.min(py);
            column.1 = column.1.max(py);
            column.2 = py;
        }
        p = p.stroke_color(rgb(*color)).line_width(1.).begin_path();
        let mut started = false;
        for (i, column) in columns.into_iter().enumerate() {
            let Some((lo, hi, last)) = column else {
                continue;
            };
            let x = i as f32;
            p = if started {
                p.line_to(x, lo)
            } else {
                p.move_to(x, lo)
            };
            p = p.line_to(x, hi).line_to(x, last);
            started = true;
        }
        p = p.stroke();
    }
    canvas(p).w(px(WIDTH)).h(px(HEIGHT))
}

fn xy(x: &[f64], y: &[f64]) -> Vec<(f64, f64)> {
    x.iter().copied().zip(y.iter().copied()).collect()
}
fn optional(x: &[f64], y: &[Option<f64>]) -> Vec<(f64, f64)> {
    x.iter()
        .zip(y)
        .filter_map(|(&x, &y)| Some((x, y?)))
        .collect()
}
fn timed(samples: &[f64], start: f64, step: f64) -> Vec<(f64, f64)> {
    samples
        .iter()
        .enumerate()
        .map(|(i, &y)| (start + i as f64 * step, y))
        .collect()
}

pub fn panel(plots: Rc<Plots>, channel: u32) -> impl IntoElement {
    let page = signal(0_usize);
    let mut nav = view().flex_row().gap_1();
    for (i, name) in [
        "Transfer",
        "Distortion",
        "Dynamics",
        "Scope",
        "Model",
        "Timing",
    ]
    .into_iter()
    .enumerate()
    {
        nav = nav.child(dynamic(move || {
            action(
                format!(
                    "{}{}",
                    if page.get() == i { "✓ " } else { "" },
                    crate::i18n::message(name)
                ),
                move || page.set(i),
            )
        }));
    }
    view().gap_2().child(nav).child(dynamic(move || {
        let r = &plots.report;
        let hz = (r.settings.start_hz, r.settings.end_hz);
        let mut v = view().gap_1();
        match page.get() {
            0 => {
                for path in r.responses.iter().filter(|p| p.input == channel) {
                    let amplitude = xy(&path.frequency_hz, &path.magnitude_db);
                    let phase = optional(&path.frequency_hz, &path.phase_degrees);
                    let impulse = timed(
                        &path.impulse,
                        f64::from(path.impulse_start_samples),
                        f64::from(path.impulse_stride),
                    );
                    v = v
                        .child(text(crate::i18n::formatted(
                            "Input {input} → output {output} · magnitude ±24 dB",
                            &[("input", (path.input + 1).to_string()), ("output", (path.output + 1).to_string())],
                        )))
                        .child(graph(&[amplitude], hz, (-24., 24.), true))
                        .child(crate::i18n::caption("Phase · ±180°"))
                        .child(graph(&[phase], hz, (-180., 180.), true));
                    if let (Some(first), Some(last)) = (impulse.first(), impulse.last()) {
                        let range = (first.0, last.0);
                        v = v
                            .child(text(crate::i18n::formatted(
                                "Impulse · {first} to {last} samples · ±1",
                                &[("first", format!("{:.0}", range.0)), ("last", format!("{:.0}", range.1))],
                            )))
                            .child(graph(&[impulse], range, (-1., 1.), false));
                    }
                }
            }
            1 => {
                if let Some(h) = r.harmonics.iter().find(|h| h.channel == channel) {
                    let orders = h
                        .orders_db
                        .iter()
                        .map(|y| optional(&h.frequency_hz, y))
                        .collect::<Vec<_>>();
                    v = v
                        .child(crate::i18n::caption("Harmonics H2–H8 · −120 to 0 dBc"))
                        .child(graph(&orders, hz, (-120., 0.), true));
                }
                if let Some(d) = r.distortion.iter().find(|d| d.channel == channel) {
                    let pct = |v: Option<f64>| {
                        v.map(|v| format!("{v:.4}%"))
                            .unwrap_or_else(|| "—".to_owned())
                    };
                    v = v.child(text(format!(
                        "THD {} · THD+N {} · IMD {}",
                        pct(d.thd_percent),
                        pct(d.thd_plus_n_percent),
                        pct(d.imd_percent)
                    )));
                    for (title, s) in [
                        ("Tone spectrum", &d.tone_spectrum),
                        ("Intermodulation spectrum", &d.imd_spectrum),
                    ] {
                        v = v
                            .child(text(crate::i18n::formatted("{title} · −120 to 0 dBFS", &[("title", crate::i18n::message(title))])))
                            .child(graph(
                                &[xy(&s.frequency_hz, &s.magnitude_dbfs)],
                                hz,
                                (-120., 0.),
                                true,
                            ));
                    }
                }
            }
            2 => {
                if let Some(d) = r.dynamics.iter().find(|d| d.channel == channel) {
                    let ramp = d
                        .ramp
                        .iter()
                        .map(|d| (d.input_dbfs, d.output_dbfs))
                        .collect();
                    let range = (r.settings.ramp_start_dbfs, r.settings.ramp_end_dbfs);
                    let seconds = d.time_seconds.last().copied().unwrap_or(1.);
                    let envelope = |y: &[f64]| {
                        d.time_seconds
                            .iter()
                            .zip(y)
                            .map(|(&x, &v)| (x, 20. * v.abs().max(1e-8).log10()))
                            .collect()
                    };
                    v = v
                        .child(text(crate::i18n::formatted(
                            "Static transfer · {low} to {high} dBFS input · −100 to +12 dBFS output",
                            &[("low", format!("{:.0}", range.0)), ("high", format!("{:.0}", range.1))],
                        )))
                        .child(graph(&[ramp], range, (-100., 12.), false))
                        .child(text(crate::i18n::formatted(
                            "Attack/release · input (teal) and output (gold) · {time} s",
                            &[("time", format!("{seconds:.2}"))],
                        )))
                        .child(graph(
                            &[envelope(&d.input_envelope), envelope(&d.output_envelope)],
                            (0., seconds),
                            (-100., 12.),
                            false,
                        ));
                }
            }
            3 => {
                if let Some(s) = r.oscilloscopes.iter().find(|s| s.channel == channel) {
                    for w in &s.waveforms {
                        let step = f64::from(s.sample_stride) / s.sample_rate;
                        v = v
                            .child(text(crate::i18n::formatted(
                                "{wave} · input (teal) and output (gold) · {time} ms",
                                &[("wave", w.waveform.clone()), ("time", format!("{:.2}", s.duration_seconds * 1000.))],
                            )))
                            .child(graph(
                                &[timed(&w.input, 0., step), timed(&w.output, 0., step)],
                                (0., s.duration_seconds),
                                (-1., 1.),
                                false,
                            ));
                    }
                }
            }
            4 => {
                if let Some(m) = r.models.iter().find(|m| m.channel == channel) {
                    let step = f64::from(m.validation_stride);
                    let end = step * m.observed.len().saturating_sub(1) as f64;
                    v = v
                        .child(text(crate::i18n::formatted(
                            "Model order {order} · validation error {error}% · {delay} samples delay",
                            &[("order", m.filters.len().to_string()), ("error", format!("{:.3}", m.validation_error_percent)), ("delay", m.delay_samples.to_string())],
                        )))
                        .child(crate::i18n::caption(if m.suitable {
                            "Model suitable"
                        } else {
                            "Model unsuitable"
                        }))
                        .child(crate::i18n::caption("Observed (teal) and predicted (gold)"))
                        .child(graph(
                            &[timed(&m.observed, 0., step), timed(&m.predicted, 0., step)],
                            (0., end),
                            (-1., 1.),
                            false,
                        ));
                }
            }
            _ => {
                let t = &r.performance;
                v = v.child(text(crate::i18n::formatted(
                    "{misses} deadline misses · {budget} µs block budget · {blocks} buffers measured",
                    &[("misses", t.deadline_misses.to_string()), ("budget", format!("{:.1}", t.budget_us)), ("blocks", t.measured_blocks.to_string())],
                )));
                for b in &t.block_sizes {
                    v = v.child(text(crate::i18n::formatted(
                        "{frames} frames · avg {avg} µs · p95 {p95} µs · p99 {p99} µs · max {max} µs",
                        &[("frames", b.block_size.to_string()), ("avg", format!("{:.1}", b.average_block_us)), ("p95", format!("{:.1}", b.p95_block_us)), ("p99", format!("{:.1}", b.p99_block_us)), ("max", format!("{:.1}", b.maximum_block_us))],
                    )));
                }
            }
        }
        v
    }))
}
