use super::fit::Curve;
use heron_dsp_runtime::protocol::{PluginAnalysisReport, PluginAnalysisSpectrogram};
use nsh_core::prelude::*;
use std::sync::Arc;

const COLS: usize = 96;
const ROWS: usize = 64;
const FLOOR: f32 = -160.0;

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

fn color(db: f32, minimum: f32, maximum: f32) -> u32 {
    let stops = [
        [21_u8, 28, 40],
        [46, 56, 96],
        [71, 124, 166],
        [87, 202, 190],
        [252, 228, 137],
    ];
    let level = ((db - minimum) / (maximum - minimum)).clamp(0., 1.) * (stops.len() - 1) as f32;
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
    pub fn view(&self, minimum: f32, maximum: f32) -> impl IntoElement + use<> {
        use super::chart::{Axes, chart};
        let size = signal((0f32, 0f32));
        let data = self.clone();
        let frame = chart(
            Axes {
                title: "2D spectrum",
                x: "s",
                y: "Hz",
                horizontal: (0., self.seconds),
                vertical: (0., self.max_hz),
                logarithmic: false,
            },
            vec![],
            None,
        );
        view()
            .relative()
            .flex_1()
            .on_layout(move |b: &Bounds<Points>| {
                let dims = (b.size.width.0, b.size.height.0);
                if size.get_untracked() != dims {
                    size.set(dims);
                }
            })
            .child(frame)
            .child(dynamic(move || {
                let (width, height) = size.get();
                let width = (width - 118.).max(1.);
                let height = (height - 105.).max(1.);
                let w = width / COLS as f32;
                let h = height / ROWS as f32;
                let mut p = Painter::new();
                for (x, column) in data.levels.as_chunks::<ROWS>().0.iter().enumerate() {
                    for (y, db) in column.iter().copied().enumerate() {
                        p = p.fill_color(rgb(color(db, minimum, maximum))).fill_rect(
                            x as f32 * w,
                            (ROWS - 1 - y) as f32 * h,
                            w + 0.25,
                            h + 0.25,
                        );
                    }
                }
                view()
                    .absolute()
                    .left(px(96.))
                    .top(px(59.))
                    .child(canvas(p).w(px(width)).h(px(height)))
            }))
    }
}
