use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const LINEAR: &str = "builtin:absolute-linear";
pub const NORMAL: &str = "builtin:relative-normal";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub shape: Shape,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Shape {
    Absolute {
        segments: Vec<Segment>,
    },
    Relative {
        base_step: f64,
        acceleration: Vec<Point>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub(super) input_start: f64,
    pub(super) input_end: f64,
    pub(super) output_start: f64,
    pub(super) output_end: f64,
    pub(super) kind: Curve,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) amount: Option<f64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Curve {
    Linear,
    #[serde(rename = "s-curve")]
    Smooth,
    Step,
    Exponential,
    Logarithmic,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub(super) events_per_second: f64,
    pub(super) multiplier: f64,
}

pub static BUILTINS: LazyLock<Vec<Profile>> = LazyLock::new(|| {
    let segment = |input_start, input_end, output_start, output_end, kind| Segment {
        input_start,
        input_end,
        output_start,
        output_end,
        kind,
        amount: None,
    };
    let absolute = |id: &str, name: &str, segments| Profile {
        id: id.into(),
        name: name.into(),
        shape: Shape::Absolute { segments },
    };
    let relative = |id: &str, name: &str, base_step| Profile {
        id: id.into(),
        name: name.into(),
        shape: Shape::Relative {
            base_step,
            acceleration: vec![],
        },
    };
    vec![
        absolute(
            LINEAR,
            "Linear",
            vec![segment(0., 1., 0., 1., Curve::Linear)],
        ),
        absolute(
            "builtin:absolute-daw-fader",
            "DAW fader",
            vec![
                segment(0., 0.25, 0., 0.588235, Curve::Smooth),
                segment(0.25, 0.75, 0.588235, 0.882353, Curve::Linear),
                segment(0.75, 1., 0.882353, 1., Curve::Linear),
            ],
        ),
        absolute(
            "builtin:absolute-reverse-linear",
            "Reverse linear",
            vec![segment(0., 1., 1., 0., Curve::Linear)],
        ),
        relative(NORMAL, "Relative normal", 1. / 127.),
        relative("builtin:relative-fine", "Relative fine", 1. / 1024.),
    ]
});

impl Shape {
    pub fn validate(&mut self) -> bool {
        match self {
            Self::Absolute { segments } => {
                segments.sort_by(|a, b| a.input_start.total_cmp(&b.input_start));
                let mut start = 0.;
                for s in segments.iter() {
                    if s.input_start != start
                        || s.input_end <= start
                        || s.input_end > 1.
                        || ![s.output_start, s.output_end]
                            .iter()
                            .all(|v| (0.0..=1.).contains(v))
                        || s.amount.is_some_and(|v| !(-32.0..=32.).contains(&v))
                    {
                        return false;
                    }
                    start = s.input_end;
                }
                start == 1.
            }
            Self::Relative {
                base_step,
                acceleration,
            } => {
                acceleration.sort_by(|a, b| a.events_per_second.total_cmp(&b.events_per_second));
                (f64::EPSILON..=1.).contains(base_step)
                    && acceleration.iter().all(|p| {
                        (0.0..=10_000.).contains(&p.events_per_second)
                            && (f64::EPSILON..=1000.).contains(&p.multiplier)
                    })
                    && acceleration
                        .windows(2)
                        .all(|w| w[0].events_per_second != w[1].events_per_second)
            }
        }
    }
    pub fn absolute(&self, value: u8) -> Option<f64> {
        let Self::Absolute { segments } = self else {
            return None;
        };
        let v = f64::from(value) / 127.;
        let s = segments
            .iter()
            .find(|s| v < s.input_end)
            .or_else(|| segments.last())?;
        let x = ((v - s.input_start) / (s.input_end - s.input_start)).clamp(0., 1.);
        let a = s.amount.unwrap_or(4.);
        let progress = match s.kind {
            Curve::Linear => x,
            Curve::Smooth => x * x * (3. - 2. * x),
            Curve::Step => f64::from(x >= 1.),
            Curve::Exponential if a.abs() >= f64::EPSILON => (a * x).exp_m1() / a.exp_m1(),
            Curve::Logarithmic if a.abs() >= f64::EPSILON => {
                let safe = a.max(-0.999999);
                (safe * x).ln_1p() / safe.ln_1p()
            }
            _ => x,
        };
        Some((s.output_start + (s.output_end - s.output_start) * progress).clamp(0., 1.))
    }
    pub fn relative(&self, delta: i16, rate: f64, current: f64) -> Option<f64> {
        let Self::Relative {
            base_step,
            acceleration,
        } = self
        else {
            return None;
        };
        if delta == 0 {
            return None;
        }
        let mut m = acceleration.first().map_or(1., |p| p.multiplier);
        for pair in acceleration.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            if rate > b.events_per_second {
                m = b.multiplier;
                continue;
            }
            let x = ((rate - a.events_per_second) / (b.events_per_second - a.events_per_second))
                .clamp(0., 1.);
            m = a.multiplier + (b.multiplier - a.multiplier) * x;
            break;
        }
        Some((current + f64::from(delta) * base_step * m).clamp(0., 1.))
    }
}
