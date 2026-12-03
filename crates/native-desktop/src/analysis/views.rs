use super::{
    chart::{Axes, Series, chart},
    controls::segment,
    plot::Plots,
};
use crate::i18n::message;
use heron_dsp_runtime::protocol::PluginAnalysisReport;
use heron_native_ui::palette;
use nsh_core::prelude::*;
use std::rc::Rc;

const HARMONICS: &[&str] = &["2D spectrum", "H2–H8", "THD", "Fundamental gain"];
const SCOPE: &[&str] = &["Time", "Waveshaping"];
const MODEL: &[&str] = &[
    "Static nonlinearity",
    "Frequency response",
    "Order response",
    "Impulse response",
    "Independent validation",
];
const DYNAMICS: &[&str] = &["Static transfer", "Attack / release"];
const WAVES: &[&str] = &["Sine", "Square", "Saw", "Triangle"];
type PointsSeries = Vec<(f64, f64)>;

#[derive(Clone, Copy)]
pub(super) struct Views {
    pages: [Signal<usize>; 7],
    channels: [Signal<usize>; 7],
    wave: Signal<usize>,
    sweep: Signal<usize>,
    logarithmic: Signal<usize>,
    magnitude: Signal<usize>,
    delay: Signal<String>,
    min: Signal<String>,
    max: Signal<String>,
}
impl Views {
    pub fn new() -> Self {
        Self {
            pages: std::array::from_fn(|_| signal(0)),
            channels: std::array::from_fn(|_| signal(0)),
            wave: signal(0),
            sweep: signal(1),
            logarithmic: signal(1),
            magnitude: signal(1),
            delay: signal(String::new()),
            min: signal("-120".into()),
            max: signal("12".into()),
        }
    }
    pub fn view(
        self,
        page: usize,
        plots: Rc<Plots>,
        overlay: Option<Rc<Plots>>,
    ) -> impl IntoElement {
        let p = palette();
        let mode = self.pages[page];
        let channel = self.channels[page];
        let index = channel.get();
        let controls = |items, value: Signal<usize>| {
            segment(items, move || value.get(), move |i| value.set(i))
        };
        let mut bar = view()
            .min_h(px(48.))
            .px(px(16.))
            .gap(px(12.))
            .items_center()
            .content_center()
            .flex_row()
            .flex_wrap()
            .bg(rgb(p.surface))
            .border_t_1()
            .border_color(rgb(p.border));
        let items = match page {
            1 => HARMONICS,
            2 => &["THD", "IMD"][..],
            3 => SCOPE,
            4 => DYNAMICS,
            5 => MODEL,
            _ => &[],
        };
        if !items.is_empty() {
            bar = bar.child(controls(items, mode));
        }
        if page == 3 {
            bar = bar.child(controls(WAVES, self.wave));
        }
        if page != 6 {
            bar = bar.child(controls(
                if plots.report.settings.mid_side {
                    &["M", "S"]
                } else {
                    &["L", "R"]
                },
                channel,
            ));
        }
        let current = mode.get();
        let r = &plots.report;
        if page == 1 {
            if current == 0 {
                let low = self
                    .min
                    .get()
                    .parse::<f32>()
                    .unwrap_or(-120.)
                    .clamp(-160., 59.);
                let high = self
                    .max
                    .get()
                    .parse::<f32>()
                    .unwrap_or(12.)
                    .clamp(low + 1., 60.);
                bar = bar
                    .child(text(message("Sweep scale")).text_size(px(10.)))
                    .child(controls(&["Linear", "Log"], self.sweep))
                    .child(view().flex_1())
                    .child(text(message("Color range")).text_size(px(10.)))
                    .child(numeric(self.min, "−120", 60.))
                    .child(numeric(self.max, "12", 60.));
                if let Some(map) = plots.maps.iter().find(|m| {
                    m.channel as usize == index && m.logarithmic == (self.sweep.get() == 1)
                }) {
                    return view().flex_1().child(map.view(low, high)).child(bar);
                }
            } else {
                bar = bar.child(controls(&["Linear", "Log"], self.logarithmic));
                if current == 1 {
                    bar = bar.child(controls(&["Linear (%)", "Log (dBc)"], self.magnitude));
                }
            }
        }
        if page == 3
            && let Some(d) = r.oscilloscopes.get(index)
        {
            bar = bar
                .child(view().flex_1())
                .child(text(message("Delay (samples)")).text_size(px(10.)))
                .child(numeric(self.delay, &d.delay_samples.to_string(), 72.));
        }
        if page == 5
            && let Some(m) = r.models.get(index)
        {
            bar = bar.child(view().flex_1()).child(
                text(crate::i18n::formatted(
                    "Fit error: {error}%",
                    &[("error", format!("{:.2}", m.validation_error_percent))],
                ))
                .text_size(px(10.))
                .text_color(rgb(if m.suitable { p.muted } else { p.warning })),
            );
        }
        let (mut axes, mut series) = self.data(page, current, index, r);
        if let Some(other) = overlay {
            for mut line in self.data(page, current, index, &other.report).1 {
                if (page == 3 && line.name == message("Input")) || line.name == "1:1" {
                    continue;
                }
                line.name = format!("{} · {}", message("Chain B"), line.name);
                line.dashed = true;
                line.ink = p.action;
                series.push(line);
            }
        }
        if axes.horizontal.0 >= axes.horizontal.1 {
            axes.horizontal = limits(&series, true);
        }
        if axes.vertical.0 >= axes.vertical.1 {
            axes.vertical = limits(&series, false);
        }
        let mut panel = view().flex_1().overflow_hidden();
        if page == 2
            && let Some(d) = r.distortion.get(index)
        {
            let pct = |v: Option<f64>| v.map(|x| format!("{x:.3}%")).unwrap_or_else(|| "—".into());
            panel = panel.child(metrics(vec![
                ("THD", pct(d.thd_percent)),
                ("THD+N", pct(d.thd_plus_n_percent)),
                ("IMD", pct(d.imd_percent)),
            ]));
        }
        if page == 6 {
            let t = &r.performance;
            panel = panel.child(metrics(vec![
                (
                    "Reported plug-in latency",
                    format!(
                        "{:.3} ms",
                        f64::from(t.reported_latency_samples) * 1000.
                            / f64::from(r.settings.sample_rate)
                    ),
                ),
                (
                    "CPU budget",
                    format!("{:.2}%", 100. * t.p99_block_us / t.budget_us),
                ),
                ("Block time", format!("{:.2} µs", t.average_block_us)),
                (
                    "P95 / P99 / max",
                    format!(
                        "{:.2} / {:.2} / {:.2} µs",
                        t.p95_block_us, t.p99_block_us, t.maximum_block_us
                    ),
                ),
                (
                    "Blocks exceeding budget",
                    format!("{} / {}", t.deadline_misses, t.measured_blocks),
                ),
                (
                    "Estimated analysis memory",
                    format!("{:.2} MiB", t.buffer_bytes as f64 / 1048576.),
                ),
            ]));
        }
        panel
            .child(chart(axes, series, None))
            .child((page != 6).then_some(bar))
    }

    fn data(
        self,
        page: usize,
        mode: usize,
        index: usize,
        r: &PluginAnalysisReport,
    ) -> (Axes, Vec<Series>) {
        let p = palette();
        let color = [
            p.input, p.action, p.pan, p.midi, p.warning, p.record, p.meter,
        ];
        let mut a = Axes {
            title: "Frequency response",
            x: "Hz",
            y: "dB",
            horizontal: (0., 0.),
            vertical: (0., 0.),
            logarithmic: false,
        };
        let mut series = vec![];
        let mut push = |name: String, points: PointsSeries, ink: u32, dashed: bool| {
            series.push(Series {
                name,
                points: Rc::new(points),
                ink,
                dashed,
            })
        };
        let freq = (r.settings.start_hz, r.settings.end_hz);
        match page {
            1 => {
                if let Some(h) = r.harmonics.get(index) {
                    a.title = HARMONICS[mode];
                    a.logarithmic = self.logarithmic.get() == 1;
                    a.horizontal = freq;
                    let points = |y: &[Option<f64>], db_to_pct: bool| {
                        h.frequency_hz
                            .iter()
                            .zip(y)
                            .filter_map(|(&x, &v)| {
                                let v = v?;
                                Some((
                                    x,
                                    if db_to_pct {
                                        100. * 10f64.powf(v / 20.)
                                    } else {
                                        v
                                    },
                                ))
                            })
                            .collect()
                    };
                    match mode {
                        1 => {
                            let percent = self.magnitude.get() == 0;
                            a.y = if percent { "%" } else { "dBc" };
                            for (i, row) in h.orders_db.iter().enumerate() {
                                push(
                                    format!("H{}", i + 2),
                                    points(row, percent),
                                    color[i % 7],
                                    false,
                                );
                            }
                        }
                        2 => {
                            a.y = "%";
                            push(
                                message("THD"),
                                points(&h.thd_percent, false),
                                p.input,
                                false,
                            );
                        }
                        3 => push(
                            message("Fundamental gain"),
                            points(&h.fundamental_gain_db, false),
                            p.input,
                            false,
                        ),
                        _ => {}
                    }
                }
            }
            2 => {
                if let Some(d) = r.distortion.get(index) {
                    let spec = if mode == 0 {
                        &d.tone_spectrum
                    } else {
                        &d.imd_spectrum
                    };
                    a.title = if mode == 0 { "THD" } else { "IMD" };
                    a.y = "dBFS";
                    a.vertical = (-160., 12.);
                    push(
                        message("Output"),
                        spec.frequency_hz
                            .iter()
                            .copied()
                            .zip(spec.magnitude_dbfs.iter().copied())
                            .collect(),
                        p.input,
                        false,
                    );
                }
            }
            3 => {
                if let Some(d) = r.oscilloscopes.get(index)
                    && let Some(w) = d.waveforms.iter().find(|w| {
                        w.waveform == ["sine", "square", "saw", "triangle"][self.wave.get()]
                    })
                {
                    a.title = "Oscilloscope";
                    a.x = if mode == 0 { "ms" } else { "FS" };
                    a.y = "FS";
                    if mode == 0 {
                        let step = f64::from(d.sample_stride) * 1000. / d.sample_rate;
                        push(message("Input"), timed(&w.input, step), p.faint, true);
                        push(message("Output"), timed(&w.output, step), p.input, false);
                    } else {
                        let shift = f64::from(
                            self.delay
                                .get()
                                .parse::<u32>()
                                .unwrap_or(d.delay_samples)
                                .min(2000),
                        ) / f64::from(d.sample_stride);
                        let n = w.input.len().min(w.output.len());
                        let pts = w
                            .input
                            .iter()
                            .take(n)
                            .enumerate()
                            .map_while(|(i, &x)| {
                                let t = i as f64 + shift;
                                if t > n.saturating_sub(1) as f64 {
                                    return None;
                                }
                                let lo = t.floor() as usize;
                                let y = w.output[lo]
                                    + (w.output[(lo + 1).min(n - 1)] - w.output[lo]) * t.fract();
                                Some((x, y))
                            })
                            .collect();
                        push(message("Output"), pts, p.input, false);
                    }
                }
            }
            4 => {
                if let Some(d) = r.dynamics.get(index) {
                    a.title = DYNAMICS[mode];
                    a.x = if mode == 0 { "dBFS" } else { "ms" };
                    a.y = "dBFS";
                    if mode == 0 {
                        let (lo, hi) = (r.settings.ramp_start_dbfs, r.settings.ramp_end_dbfs);
                        a.horizontal = (lo, hi);
                        push(
                            message("Output level"),
                            d.ramp
                                .iter()
                                .map(|v| (v.input_dbfs, v.output_dbfs))
                                .collect(),
                            p.input,
                            false,
                        );
                        push("1:1".into(), vec![(lo, lo), (hi, hi)], p.faint, true);
                    } else {
                        let env = |v: &[f64]| {
                            d.time_seconds
                                .iter()
                                .zip(v)
                                .map(|(&x, &y)| (1000. * x, 20. * y.max(1e-12).log10()))
                                .collect()
                        };
                        push(
                            message("Input level"),
                            env(&d.input_envelope),
                            p.faint,
                            true,
                        );
                        push(
                            message("Output level"),
                            env(&d.output_envelope),
                            p.input,
                            false,
                        );
                    }
                }
            }
            5 => {
                if let Some(m) = r.models.get(index) {
                    a.title = MODEL[mode];
                    let rate = f64::from(r.settings.sample_rate);
                    a.y = "FS";
                    match mode {
                        0 => {
                            a.x = "FS";
                            let gain: Vec<_> =
                                m.filters.iter().map(|f| f.iter().sum::<f64>()).collect();
                            push(
                                "f(x)".into(),
                                (0..=256)
                                    .map(|i| {
                                        let x = f64::from(i) / 128. - 1.;
                                        let y = gain
                                            .iter()
                                            .enumerate()
                                            .fold(m.dc_offset, |s, (i, g)| {
                                                s + g * x.powi(i as i32 + 1)
                                            });
                                        (x * m.input_scale, y)
                                    })
                                    .collect(),
                                p.input,
                                false,
                            );
                        }
                        1 | 2 => {
                            a.x = "Hz";
                            a.y = "dB";
                            a.horizontal = freq;
                            a.logarithmic = true;
                            for (i, filter) in m
                                .filters
                                .iter()
                                .take(if mode == 1 { 1 } else { m.filters.len() })
                                .enumerate()
                            {
                                let points = (0..192)
                                    .map(|j| {
                                        let hz =
                                            freq.0 * (freq.1 / freq.0).powf(f64::from(j) / 191.);
                                        let (re, im) = filter.iter().enumerate().fold(
                                            (0., 0.),
                                            |(re, im), (k, v)| {
                                                let (sn, cs) =
                                                    (std::f64::consts::TAU * hz * k as f64 / rate)
                                                        .sin_cos();
                                                (re + v * cs, im - v * sn)
                                            },
                                        );
                                        (hz, 20. * re.hypot(im).max(1e-12).log10())
                                    })
                                    .collect();
                                push(format!("H{}", i + 1), points, color[i % 7], false);
                            }
                        }
                        3 => {
                            a.x = "ms";
                            if let Some(f) = m.filters.first() {
                                push("H".into(), timed(f, 1000. / rate), p.input, false);
                            }
                        }
                        _ => {
                            a.x = "ms";
                            let step = f64::from(m.validation_stride) * 1000. / rate;
                            push(
                                message("Measured"),
                                timed(&m.observed, step),
                                p.input,
                                false,
                            );
                            push(message("Model"), timed(&m.predicted, step), p.action, true);
                        }
                    }
                }
            }
            _ => {
                let t = &r.performance;
                a.title = "Block performance";
                a.x = "smp";
                a.y = "µs";
                push(
                    message("Block time"),
                    t.block_sizes
                        .iter()
                        .map(|b| (f64::from(b.block_size), b.average_block_us))
                        .collect(),
                    p.input,
                    false,
                );
                push(
                    "P99".into(),
                    t.block_sizes
                        .iter()
                        .map(|b| (f64::from(b.block_size), b.p99_block_us))
                        .collect(),
                    p.input,
                    true,
                );
            }
        }
        (a, series)
    }
}
fn timed(values: &[f64], step: f64) -> PointsSeries {
    values
        .iter()
        .enumerate()
        .map(|(i, &y)| (i as f64 * step, y))
        .collect()
}
fn limits(series: &[Series], horizontal: bool) -> (f64, f64) {
    let (lo, hi) = series
        .iter()
        .flat_map(|v| v.points.iter())
        .map(|&(x, y)| if horizontal { x } else { y })
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
    if !lo.is_finite() || !hi.is_finite() {
        (0., 1.)
    } else if lo >= hi {
        (lo - 1., hi + 1.)
    } else {
        (lo, hi)
    }
}
fn numeric(value: Signal<String>, hint: &str, width: f32) -> impl IntoElement + use<> {
    let p = palette();
    nsh_core::element::input()
        .w(px(width))
        .h(px(29.))
        .px(px(7.))
        .border_1()
        .border_color(rgb(p.border))
        .rounded(px(6.))
        .bg(rgb(p.surface))
        .placeholder(hint.to_owned())
        .value(value)
        .on_change(move |v: &str| value.set(v.into()))
}
fn metrics(items: Vec<(&'static str, String)>) -> impl IntoElement {
    let p = palette();
    let mut row = view()
        .min_h(px(65.))
        .flex_row()
        .flex_wrap()
        .bg(rgb(p.surface))
        .border_b_1()
        .border_color(rgb(p.border));
    for (label, value) in items {
        row = row.child(
            view()
                .flex_1()
                .min_w(px(100.))
                .p(px(12.))
                .gap(px(4.))
                .border_r_1()
                .border_color(rgb(p.border))
                .child(
                    text(message(label))
                        .text_color(rgb(p.muted))
                        .text_size(px(10.)),
                )
                .child(
                    text(value)
                        .font_family("Cascadia Mono")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(13.)),
                ),
        );
    }
    row
}
