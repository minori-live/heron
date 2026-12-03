mod biquad;
mod optimizer;
#[cfg(test)]
mod tests;
mod window;

pub use window::Companion;

use biquad::{Band, Grid};
use heron_dsp_runtime::protocol::{PluginAnalysisResponse, PluginAnalysisSettings};
use optimizer::Context;
use std::sync::atomic::AtomicBool;

#[derive(Debug, PartialEq)]
pub struct Curve {
    pub input: u32,
    pub output: u32,
    pub rate: f64,
    pub mid_side: bool,
    pub hz: Vec<f64>,
    pub db: Vec<f64>,
    quality: Result<Vec<&'static str>, &'static str>,
}

impl Curve {
    pub fn measured(r: &PluginAnalysisResponse, settings: &PluginAnalysisSettings) -> Self {
        let quality = if !r.silence_rms.is_finite()
            || r.silence_rms < 0.
            || !r.repeat_error_percent.is_finite()
            || r.repeat_error_percent < 0.
            || !settings.level_dbfs.is_finite()
        {
            Err("Invalid measurement")
        } else if r.tail_truncated {
            Err("Measurement tail is truncated")
        } else if r.repeat_error_percent > 10. {
            Err("Response varies between measurements")
        } else {
            let mut warnings = Vec::new();
            if r.input != r.output {
                warnings.push("Cross-channel response");
            }
            if r.repeat_error_percent > 1. {
                warnings.push("Repeat variation exceeds 1%");
            }
            if 20. * r.silence_rms.log10() - settings.level_dbfs > -80. {
                warnings.push("Noise present");
            }
            Ok(warnings)
        };
        Self {
            input: r.input,
            mid_side: settings.mid_side,
            output: r.output,
            rate: f64::from(settings.sample_rate),
            hz: r.frequency_hz.clone(),
            db: r.magnitude_db.clone(),
            quality,
        }
    }

    fn fit(&self, quota: usize, cancel: &AtomicBool) -> Result<Fit, String> {
        let mut warnings = self.quality.clone()?;
        if !(1..=24).contains(&quota)
            || !(8000. ..=384000.).contains(&self.rate)
            || !(64..=4096).contains(&self.hz.len())
            || self.hz.len() != self.db.len()
            || self
                .hz
                .iter()
                .any(|&f| !f.is_finite() || f <= 0. || f >= self.rate * 0.5)
            || self.hz.windows(2).any(|w| w[0] >= w[1])
            || self.db.iter().any(|d| !d.is_finite())
        {
            return Err("Invalid frequency response".into());
        }
        let first = self.hz[0];
        let last = self.hz[self.hz.len() - 1];
        let peak = self.db.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if peak < -80. {
            return Err("No measurable signal".into());
        }
        if last / first < 4. || self.db.iter().any(|&db| db <= -100. || db > 80.) {
            return Err("Unreliable frequency response".into());
        }
        if peak < -40. {
            warnings.push("Low signal level");
        }
        if first > 30. || last < 18000_f64.min(self.rate * 0.4) {
            warnings.push("Limited frequency range");
        }
        let mut roughness: Vec<_> = self
            .db
            .windows(3)
            .map(|d| (d[1] - (d[0] + d[2]) / 2.).abs())
            .collect();
        roughness.sort_unstable_by(f64::total_cmp);
        if roughness[roughness.len() / 2] > 1. {
            return Err("Frequency response is too irregular".into());
        }
        if roughness[roughness.len() * 4 / 5] > 0.5 {
            warnings.push("Irregular frequency response");
        }
        let low = first.max(10.);
        let high = last.min(self.rate * 0.475).min(24000.);
        if low >= high {
            return Err("Insufficient frequency range".into());
        }
        let ctx = Context {
            grid: Grid::new(self.rate, &self.hz),
            hz: &self.hz,
            target: &self.db,
            low,
            high,
            cancel,
        };
        let best = ctx.search(quota)?;
        let rms = (best.residual.iter().map(|d| d * d).sum::<f64>() / self.db.len() as f64).sqrt();
        let max = best.residual.iter().map(|v| v.abs()).fold(0., f64::max);
        if rms > 1. || max > 3. {
            warnings.push("Fit exceeds 1 dB RMS or 3 dB peak error");
        }
        if best.bands.iter().any(|b| b.q > 6.) {
            warnings.push("Narrow filter feature");
        }
        if best.gain.abs() >= 59.99
            || best.bands.iter().any(|b| {
                b.db.abs() >= 23.99
                    || b.q <= 0.202
                    || b.q >= 11.88
                    || b.hz <= low * 1.01
                    || b.hz >= high * 0.99
            })
        {
            warnings.push("Filter reached a parameter limit");
        }
        let fitted = self
            .db
            .iter()
            .zip(&best.residual)
            .map(|(db, r)| db - r)
            .collect();
        let mut bands = best.bands;
        bands.sort_by(|a, b| a.hz.total_cmp(&b.hz));
        Ok(Fit {
            bands,
            gain: best.gain,
            rms,
            max,
            fitted,
            residual: best.residual,
            warnings,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Fit {
    bands: Vec<Band>,
    gain: f64,
    rms: f64,
    max: f64,
    fitted: Vec<f64>,
    residual: Vec<f64>,
    warnings: Vec<&'static str>,
}

impl Fit {
    fn preset(&self) -> serde_json::Value {
        let bands: Vec<_> = self
            .bands
            .iter()
            .enumerate()
            .map(|(i, b)| {
                serde_json::json!({
                    "id":i+1,"enabled":true,"shape":b.shape,"frequency_hz":b.hz,"gain_db":b.db,
                    "q":b.q,"slope_db_oct":12,"channel":"Stereo"
                })
            })
            .collect();
        serde_json::json!({"format":"heron-eq","version":1,"config":{"bands":bands,"output_gain_db":self.gain,"bypass":false,"processing_mode":"ZeroLatency"}})
    }
}
