use super::biquad::{Band, Grid, Shape};
use std::{
    collections::HashSet,
    f64::consts::FRAC_1_SQRT_2,
    sync::atomic::{AtomicBool, Ordering},
};

pub struct Context<'a> {
    pub grid: Grid,
    pub hz: &'a [f64],
    pub target: &'a [f64],
    pub low: f64,
    pub high: f64,
    pub cancel: &'a AtomicBool,
}

#[derive(Clone)]
pub struct Candidate {
    pub bands: Vec<Band>,
    pub gain: f64,
    pub residual: Vec<f64>,
    loss: f64,
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

impl Context<'_> {
    fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            Err("Fit cancelled".into())
        } else {
            Ok(())
        }
    }

    fn evaluate(&self, bands: Vec<Band>) -> Candidate {
        let mut residual = self.target.to_vec();
        for &band in &bands {
            for (bin, value) in residual.iter_mut().zip(self.grid.response(band)) {
                *bin -= value;
            }
        }
        let gain = mean(&residual).clamp(-60., 60.);
        for value in &mut residual {
            *value -= gain;
        }
        let loss = dot(&residual, &residual) / residual.len() as f64;
        Candidate {
            bands,
            residual,
            gain,
            loss,
        }
    }

    fn band(&self, shape: Shape, p: [f64; 3]) -> Band {
        Band {
            shape,
            hz: p[0].exp().clamp(self.low, self.high),
            db: (p[1] * 12.).clamp(-24., 24.),
            q: p[2].exp().clamp(0.2, 12.),
        }
    }

    fn starts(&self, best: &Candidate) -> Result<Vec<Candidate>, String> {
        let mut freqs: Vec<_> = (0..28)
            .map(|i| self.low * (self.high / self.low).powf(f64::from(i) / 27.))
            .collect();
        let mut order: Vec<_> = (0..best.residual.len()).collect();
        order.sort_unstable_by(|&a, &b| best.residual[b].abs().total_cmp(&best.residual[a].abs()));
        freqs.extend(
            order
                .iter()
                .take(8)
                .map(|&i| self.hz[i].clamp(self.low, self.high)),
        );
        let mut starts = Vec::new();
        for shape in [Shape::Bell, Shape::LowShelf, Shape::HighShelf] {
            let mut candidates = Vec::new();
            for &hz in &freqs {
                self.check()?;
                for q in [0.4, FRAC_1_SQRT_2, 1.5, 4., 8.] {
                    let mut band = Band {
                        shape,
                        hz,
                        q,
                        db: 6.,
                    };
                    let mut section = self.grid.response(band);
                    let center = mean(&section);
                    for value in &mut section {
                        *value -= center;
                    }
                    let norm = dot(&section, &section);
                    if norm < 1e-8 {
                        continue;
                    }
                    band.db = (6. * dot(&section, &best.residual) / norm).clamp(-24., 24.);
                    if band.db.abs() < 0.02 {
                        continue;
                    }
                    let response = self.grid.response(band);
                    let gain = (best.gain - mean(&response)).clamp(-60., 60.);
                    let loss: f64 = best
                        .residual
                        .iter()
                        .zip(response)
                        .map(|(r, s)| (r + best.gain - gain - s).powi(2))
                        .sum();
                    candidates.push((loss, band));
                }
            }
            candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut diverse = Vec::<Band>::new();
            for (_, band) in candidates {
                if diverse.iter().all(|other| {
                    (band.hz / other.hz).ln().abs() > 0.3 || (band.q / other.q).ln().abs() > 0.6
                }) {
                    diverse.push(band);
                    let mut bands = best.bands.clone();
                    bands.push(band);
                    starts.push(self.evaluate(bands));
                    if diverse.len() == 3 {
                        break;
                    }
                }
            }
        }
        Ok(starts)
    }

    fn restarts(&self, count: usize) -> Vec<Candidate> {
        let center = mean(self.target);
        let mut starts = Vec::new();
        for shift in [-0.06, 0.06] {
            for low_shelf in [false, true] {
                for high_shelf in [false, true] {
                    let bands = (0..count)
                        .map(|i| {
                            let t = ((i + 1) as f64 / (count + 1) as f64 + shift).clamp(0.05, 0.95);
                            let (shape, bin) = if i == 0 && low_shelf {
                                (Shape::LowShelf, 0)
                            } else if i == count - 1 && high_shelf {
                                (Shape::HighShelf, self.hz.len() - 1)
                            } else {
                                (
                                    Shape::Bell,
                                    (t * (self.hz.len() - 1) as f64).round() as usize,
                                )
                            };
                            let db = (self.target[bin] - center).clamp(-24., 24.);
                            Band {
                                shape,
                                hz: self.low * (self.high / self.low).powf(t),
                                db: if db.abs() < 0.1 { 0.1 } else { db },
                                q: FRAC_1_SQRT_2,
                            }
                        })
                        .collect();
                    starts.push(self.evaluate(bands));
                }
            }
        }
        starts
    }

    fn refine(&self, mut best: Candidate) -> Result<Candidate, String> {
        let mut damping = 0.01_f64;
        for _ in 0..55 {
            self.check()?;
            if best.loss < 1e-8 {
                break;
            }
            let mut jac = Vec::new();
            for band in &best.bands {
                for k in 0..3 {
                    let mut lo = params(band);
                    let mut hi = lo;
                    lo[k] -= 0.001;
                    hi[k] += 0.001;
                    let lo = self.band(band.shape, lo);
                    let hi = self.band(band.shape, hi);
                    let step = params(&hi)[k] - params(&lo)[k];
                    let mut column: Vec<_> = self
                        .grid
                        .response(hi)
                        .into_iter()
                        .zip(self.grid.response(lo))
                        .map(|(h, l)| (h - l) / step)
                        .collect();
                    if best.gain.abs() < 60. {
                        let offset = mean(&column);
                        for value in &mut column {
                            *value -= offset;
                        }
                    }
                    jac.push(column);
                }
            }
            let size = jac.len();
            let mut matrix = vec![vec![0.; size + 1]; size];
            for (l, col) in jac.iter().enumerate() {
                for (r, other) in jac[..=l].iter().enumerate() {
                    let v = dot(col, other);
                    matrix[l][r] = v;
                    matrix[r][l] = v;
                }
                matrix[l][l] += damping * matrix[l][l].max(1.);
                matrix[l][size] = dot(col, &best.residual);
            }
            let Some(step) = solve(matrix) else {
                break;
            };
            let next = self.evaluate(
                best.bands
                    .iter()
                    .zip(step.as_chunks::<3>().0)
                    .map(|(band, step)| {
                        let mut p = params(band);
                        for (value, delta) in p.iter_mut().zip(step) {
                            *value += delta.clamp(-0.7, 0.7);
                        }
                        self.band(band.shape, p)
                    })
                    .collect(),
            );
            if next.loss < best.loss {
                let delta = best.loss - next.loss;
                best = next;
                damping = (damping / 3.).max(1e-7);
                if delta < 1e-10 * best.loss.max(1.) {
                    break;
                }
            } else {
                damping *= 8.;
                if damping > 1e8 {
                    break;
                }
            }
        }
        Ok(best)
    }

    pub fn search(&self, quota: usize) -> Result<Candidate, String> {
        let mut best = self.evaluate(vec![]);
        let mut beam = vec![best.clone()];
        for count in 1..=quota {
            self.check()?;
            if best.loss < 0.0001 {
                break;
            }
            let mut starts = Vec::new();
            for previous in &beam {
                starts.extend(self.starts(previous)?);
            }
            if count > 1 {
                starts.extend(self.restarts(count));
            }
            let mut next = Vec::new();
            for initial in starts {
                let result = self.refine(initial)?;
                if result.loss.is_finite() {
                    next.push(result);
                }
            }
            next.sort_unstable_by(|a, b| a.loss.total_cmp(&b.loss));
            let Some(first) = next.first() else {
                break;
            };
            if best.loss - first.loss < 0.000025_f64.max(best.loss * 0.0001) {
                break;
            }
            best = first.clone();
            let mut counts = HashSet::new();
            beam = next
                .into_iter()
                .filter(|c| {
                    counts.insert(c.bands.iter().filter(|b| b.shape == Shape::Bell).count())
                })
                .take(3)
                .collect();
        }
        Ok(best)
    }
}

fn params(band: &Band) -> [f64; 3] {
    [band.hz.ln(), band.db / 12., band.q.ln()]
}

/// Solve the damped normal equations with partial pivoting.
fn solve(mut rows: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = rows.len();
    for col in 0..n {
        let pivot = (col..n).max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))?;
        rows.swap(col, pivot);
        let divisor = rows[col][col];
        if divisor.abs() < 1e-12 {
            return None;
        }
        for value in &mut rows[col][col..] {
            *value /= divisor;
        }
        let pivot = rows[col][col..].to_vec();
        for (i, row) in rows.iter_mut().enumerate() {
            if i != col {
                let factor = row[col];
                for (v, p) in row[col..].iter_mut().zip(&pivot) {
                    *v -= factor * p;
                }
            }
        }
    }
    Some(rows.into_iter().map(|r| r[n]).collect())
}
