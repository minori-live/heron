use super::{
    chart::{Axes, Series, chart, extent},
    controls::{check, pill, segment},
    path_name,
    plot::Plots,
};
use crate::i18n::message;
use heron_native_ui::{choice, palette};
use nsh_core::prelude::*;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(super) struct Linear {
    pub path: Signal<Option<(u32, u32)>>,
    mode: Signal<usize>,
    compensate: Signal<bool>,
    stored: Signal<Vec<Series>>,
}
impl Linear {
    pub fn new() -> Self {
        Self {
            path: signal(None),
            mode: signal(0),
            compensate: signal(false),
            stored: signal(vec![]),
        }
    }
    fn series(&self, report: &Plots, compare: Option<bool>) -> Vec<Series> {
        let p = palette();
        let r = &report.report;
        let path = self.path.get();
        let mode = self.mode.get();
        let compensate = self.compensate.get();
        r.responses
            .iter()
            .filter(|c| path.map_or(c.input == c.output, |k| k == (c.input, c.output)))
            .enumerate()
            .map(|(i, c)| {
                let delay = if compensate {
                    f64::from(c.delay_samples.unwrap_or(0))
                } else {
                    0.
                };
                let rate = f64::from(r.settings.sample_rate);
                let points = match mode {
                    1 => c
                        .frequency_hz
                        .iter()
                        .zip(&c.phase_degrees)
                        .filter_map(|(&hz, &y)| Some((hz, y? + 360. * hz * delay / rate)))
                        .collect(),
                    2 => c
                        .impulse
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            (
                                (f64::from(c.impulse_start_samples)
                                    + i as f64 * f64::from(c.impulse_stride)
                                    - delay)
                                    * 1000.
                                    / rate,
                                v,
                            )
                        })
                        .collect(),
                    _ => c
                        .frequency_hz
                        .iter()
                        .copied()
                        .zip(c.magnitude_db.iter().copied())
                        .collect(),
                };
                let path = path_name(r.settings.mid_side, c.input, c.output);
                Series {
                    name: match compare {
                        Some(b) => format!(
                            "{} · {path}",
                            message(if b { "Chain B" } else { "Chain A" })
                        ),
                        None => path,
                    },
                    points: Rc::new(points),
                    ink: if i == 0 { p.input } else { p.action },
                    dashed: compare == Some(true),
                }
            })
            .collect()
    }
    pub fn view(
        self,
        report: Rc<Plots>,
        overlay: Option<Rc<Plots>>,
        fit: super::fit::Companion,
        can_fit: bool,
    ) -> impl IntoElement {
        let p = palette();
        let s = &report.report.settings;
        let mut current = self.series(&report, overlay.as_ref().map(|_| false));
        if let Some(other) = overlay.as_ref() {
            current.extend(self.series(other, Some(true)));
        }
        let mut displayed = self.stored.get();
        displayed.extend(current.clone());
        let mode = self.mode.get();
        let axes = Axes {
            title: ["Frequency response", "Phase", "Impulse response"][mode],
            x: if mode == 2 { "ms" } else { "Hz" },
            y: ["dB", "°", "FS"][mode],
            horizontal: if mode == 2 {
                let t = displayed
                    .iter()
                    .flat_map(|s| s.points.first().zip(s.points.last()))
                    .fold((0f64, 0f64), |(a, b), (lo, hi)| (a.min(lo.0), b.max(hi.0)));
                (t.0, t.1.max(t.0 + 0.01))
            } else {
                (s.start_hz, s.end_hz)
            },
            vertical: extent(&displayed, [6., 3., 1.][mode]),
            logarithmic: mode != 2,
        };
        let mut options = vec![(
            "direct".to_owned(),
            if s.mid_side {
                "M + S".into()
            } else {
                "L + R".into()
            },
        )];
        for c in &report.report.responses {
            options.push((
                format!("{}/{}", c.input, c.output),
                path_name(s.mid_side, c.input, c.output),
            ));
        }
        let selected = self
            .path
            .get()
            .map(|(i, o)| format!("{i}/{o}"))
            .unwrap_or_else(|| "direct".into());
        let can_clear = !self.stored.get().is_empty();
        let parallel = overlay.is_some();
        view()
            .flex_1()
            .overflow_hidden()
            .child(chart(axes, displayed, None))
            .child(
                view()
                    .min_h(px(48.))
                    .content_center()
                    .flex_shrink_0()
                    .px(px(16.))
                    .gap(px(12.))
                    .items_center()
                    .flex_row()
                    .flex_wrap()
                    .bg(rgb(p.surface))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(segment(
                        &["Magnitude", "Phase", "Impulse response"],
                        move || self.mode.get(),
                        move |i| {
                            if self.mode.get_untracked() != i {
                                self.mode.set(i);
                                self.stored.set(vec![]);
                            }
                        },
                    ))
                    .child(view().w(px(140.)).child(choice(
                        message("Input → output"),
                        options,
                        selected,
                        move |v| {
                            self.path.set(
                                v.split_once('/')
                                    .and_then(|(i, o)| Some((i.parse().ok()?, o.parse().ok()?))),
                            )
                        },
                    )))
                    .child(check("Compensate measured delay", self.compensate))
                    .child(view().flex_1())
                    .child(pill("Store", false, false, move || {
                        let mut copy = current.clone();
                        for line in &mut copy {
                            line.dashed = true;
                            line.ink = p.faint;
                            line.name = format!("{} · {}", line.name, message("Stored"));
                        }
                        self.stored.set(copy);
                    }))
                    .child(pill("Clear", false, !can_clear, move || {
                        self.stored.set(vec![])
                    }))
                    .child((can_fit && self.path.get().is_some()).then(|| {
                        pill("EQ Fit", false, false, move || {
                            fit.open(if parallel {
                                fit.lane.get_untracked()
                            } else {
                                0
                            })
                        })
                    })),
            )
    }
}
