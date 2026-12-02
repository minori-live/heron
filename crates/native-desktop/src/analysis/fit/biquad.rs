use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Shape {
    Bell,
    LowShelf,
    HighShelf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub shape: Shape,
    pub hz: f64,
    pub db: f64,
    pub q: f64,
}

pub struct Grid {
    rate: f64,
    bins: Vec<[f64; 4]>,
}

impl Grid {
    pub fn new(rate: f64, hz: &[f64]) -> Self {
        let bins = hz
            .iter()
            .map(|&f| {
                let angle = TAU * f / rate;
                let (s, c) = angle.sin_cos();
                let (s2, c2) = (2. * angle).sin_cos();
                [c, s, c2, s2]
            })
            .collect();
        Self { rate, bins }
    }

    /// RBJ's Q convention is shared by Heron EQ's bell and shelving sections.
    pub fn response(&self, band: Band) -> Vec<f64> {
        let (s, c) = (TAU * band.hz / self.rate).sin_cos();
        let a = 10_f64.powf(band.db / 40.);
        let alpha = s / (2. * band.q);
        let b = 2. * a.sqrt() * alpha;
        let p = a + 1.;
        let m = a - 1.;
        let (top, bottom) = match band.shape {
            Shape::Bell => (
                [1. + alpha * a, -2. * c, 1. - alpha * a],
                [1. + alpha / a, -2. * c, 1. - alpha / a],
            ),
            Shape::LowShelf => (
                [
                    a * (p - m * c + b),
                    2. * a * (m - p * c),
                    a * (p - m * c - b),
                ],
                [p + m * c + b, -2. * (m + p * c), p + m * c - b],
            ),
            Shape::HighShelf => (
                [
                    a * (p + m * c + b),
                    -2. * a * (m + p * c),
                    a * (p + m * c - b),
                ],
                [p - m * c + b, 2. * (m - p * c), p - m * c - b],
            ),
        };
        self.bins
            .iter()
            .map(|&[c, s, c2, s2]| {
                let power = |[b0, b1, b2]: [f64; 3]| {
                    (b0 + b1 * c + b2 * c2).powi(2) + (b1 * s + b2 * s2).powi(2)
                };
                10. * (power(top) / power(bottom)).log10()
            })
            .collect()
    }
}
