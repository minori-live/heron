use super::fit::Curve;
use heron_dsp_runtime::protocol::{PluginAnalysisReport, PluginAnalysisSpectrogram};
use nsh_core::prelude::*;
use std::sync::Arc;

const COLS: usize = 96;
const ROWS: usize = 64;
const WIDTH: f32 = 480.0;
const HEIGHT: f32 = 168.0;
const FLOOR: f32 = -100.0;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq)]
pub struct Heatmap {
    pub channel: u32,
    pub logarithmic: bool,
    pub seconds: f64,
    pub max_hz: f64,
    levels: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plots {
    pub report: Box<PluginAnalysisReport>,
    pub maps: Vec<Heatmap>,
    pub curves: Vec<Arc<Curve>>,
    pub latency: u32,
    pub block_us: f64,
}

impl Heatmap {
    fn measured(src: &PluginAnalysisSpectrogram) -> Result<Self, String> {
        let columns = src.columns as usize;
        let rows = src.rows as usize;
        if columns == 0 || rows == 0 || columns.checked_mul(rows) != Some(src.magnitude_dbfs.len())
        {
            return Err("Incomplete measured spectrum".into());
        }
        let mut levels = vec![FLOOR; COLS * ROWS];
        for (x, column) in src.magnitude_dbfs.chunks_exact(rows).enumerate() {
            for (y, db) in column.iter().enumerate() {
                let bin = &mut levels[(x * COLS / columns) * ROWS + y * ROWS / rows];
                if db.is_finite() {
                    *bin = bin.max(*db);
                }
            }
        }
        Ok(Self {
            channel: src.channel,
            logarithmic: src.logarithmic_sweep,
            seconds: src.duration_seconds,
            max_hz: src.maximum_frequency_hz,
            levels,
        })
    }
}

impl Plots {
    pub fn from_report(mut report: Box<PluginAnalysisReport>) -> Result<Self, String> {
        let maps = report
            .spectrograms
            .iter()
            .map(Heatmap::measured)
            .collect::<Result<Vec<_>, _>>()?;
        if maps.is_empty() {
            return Err("Measurement has no spectrum".into());
        }
        let curves = report
            .responses
            .iter()
            .map(|r| Arc::new(Curve::measured(r, &report.settings)))
            .collect();
        report.spectrograms.clear();
        Ok(Self {
            maps,
            curves,
            latency: report.performance.reported_latency_samples,
            block_us: report.performance.p95_block_us,
            report,
        })
    }
}

pub(super) fn trace(hz: &[f64], series: &[(&[f64], u32)]) -> impl IntoElement + use<> {
    let mut p = Painter::new()
        .fill_color(rgb(0x17202a))
        .fill_rect(0., 0., WIDTH, 80.)
        .stroke_color(rgb(0x506574))
        .line_width(1.)
        .begin_path()
        .move_to(0., 40.)
        .line_to(WIDTH, 40.)
        .stroke();
    let low = hz.first().copied().unwrap_or(20.);
    let high = hz.last().copied().unwrap_or(20000.);
    let range = (high / low).ln();
    for &(db, color) in series {
        let mut started = false;
        p = p.stroke_color(rgb(color)).line_width(1.5).begin_path();
        for (&hz, &db) in hz.iter().zip(db) {
            if !(low..=high).contains(&hz) || !db.is_finite() || range <= 0. {
                continue;
            }
            let x = ((hz / low).ln() / range) as f32 * WIDTH;
            let y = (0.5 - db.clamp(-24., 24.) / 48.) as f32 * 80.;
            p = if started {
                p.line_to(x, y)
            } else {
                p.move_to(x, y)
            };
            started = true;
        }
        p = p.stroke();
    }
    canvas(p).w(px(WIDTH)).h(px(80.))
}

fn color(db: f32) -> u32 {
    let stops = [
        [21_u8, 28, 40],
        [46, 56, 96],
        [71, 124, 166],
        [87, 202, 190],
        [252, 228, 137],
    ];
    let level = ((db - FLOOR) / -FLOOR).clamp(0., 1.) * (stops.len() - 1) as f32;
    let low = (level as usize).min(stops.len() - 2);
    let blend = level - low as f32;
    let component = |i: usize| {
        u32::from(
            (f32::from(stops[low][i]) * (1. - blend) + f32::from(stops[low + 1][i]) * blend).round()
                as u8,
        )
    };
    (component(0) << 16) | (component(1) << 8) | component(2)
}

impl Heatmap {
    pub fn view(&self) -> impl IntoElement {
        let w = WIDTH / COLS as f32;
        let h = HEIGHT / ROWS as f32;
        let mut p = Painter::new();
        for (x, column) in self.levels.as_chunks::<ROWS>().0.iter().enumerate() {
            for (y, db) in column.iter().copied().enumerate() {
                p = p.fill_color(rgb(color(db))).fill_rect(
                    x as f32 * w,
                    (ROWS - 1 - y) as f32 * h,
                    w + 0.25,
                    h + 0.25,
                );
            }
        }
        view()
            .gap_1()
            .child(text(crate::i18n::formatted(
                "Sweep spectrum · 0 – {max} kHz",
                &[("max", format!("{:.0}", self.max_hz / 1000.))],
            )))
            .child(canvas(p).w(px(WIDTH)).h(px(HEIGHT)))
            .child(
                view()
                    .w(px(WIDTH))
                    .flex_row()
                    .justify_between()
                    .child(crate::i18n::caption("0 s"))
                    .child(crate::i18n::caption("−100 to 0 dBFS"))
                    .child(text(format!("{:.2} s", self.seconds))),
            )
    }
}
