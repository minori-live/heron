use crate::arrangement::PROJECT_SAMPLE_RATE;
use heron_dsp_runtime::{
    MUSICAL_TICKS_PER_QUARTER,
    protocol::TrackFreezeMode,
    tempo::{TempoMap, TimeSignatureEvent},
};
use nsh_core::{prelude::*, storage::Storage};
use std::collections::BTreeMap;

pub(super) const QUARTER: u64 = MUSICAL_TICKS_PER_QUARTER as u64;
pub(super) fn rail() -> f32 {
    if window().width.0 <= 1100. {
        204.
    } else {
        220.
    }
}
pub(super) const RULER: f32 = 43.;
pub(super) const GLOBAL_HEIGHT: f32 = 240.;
const SHOW_FREEZE: &str = "studio-show-freeze-button";
const GLOBAL_TRACKS: &str = "studio-global-tracks-expanded";

#[derive(Clone, Copy)]
pub(in crate::studio) struct Viewport {
    pub(super) origin: Signal<u64>,
    pub(super) quarter: Signal<f32>,
    pub(super) width: Signal<f32>,
    pub(super) height: Signal<f32>,
    scales: Signal<BTreeMap<String, f32>>,
    pub(super) freeze_modes: Signal<BTreeMap<String, TrackFreezeMode>>,
    pub(super) show_freeze: Signal<bool>,
    pub(super) amplitude: Signal<f32>,
    pub(super) globals: Signal<bool>,
    pub(super) canvas: ElementRef,
    pub(super) offset: Signal<f32>,
    pub(super) markers: [Signal<u64>; 3],
    pub(in crate::studio) clipboard: Signal<Option<super::commands::Region>>,
}
impl Viewport {
    pub(in crate::studio) fn new() -> Self {
        Self {
            origin: signal(0),
            quarter: signal(50.),
            width: signal(700.),
            height: signal(104.),
            scales: signal(Default::default()),
            freeze_modes: signal(Default::default()),
            show_freeze: signal(Storage::get_item(SHOW_FREEZE).as_deref() != Some("false")),
            amplitude: signal(1.),
            globals: signal(Storage::get_item(GLOBAL_TRACKS).as_deref() != Some("false")),
            canvas: element_ref(),
            offset: signal(0.),
            markers: std::array::from_fn(|_| signal(0)),
            clipboard: signal(None),
        }
    }
    pub(super) fn toggle_globals(self) {
        let expanded = !self.globals.get_untracked();
        self.globals.set(expanded);
        let _ = Storage::set_item(GLOBAL_TRACKS, if expanded { "true" } else { "false" });
    }
    pub(super) fn track_height(self, id: &str) -> f32 {
        self.height.get() * self.scales.with(|s| s.get(id).copied().unwrap_or(1.))
    }
    pub(super) fn scale_track(self, id: &str, scale: f32) {
        self.scales.update(|s| {
            if scale == 1. {
                s.remove(id);
            } else {
                s.insert(id.into(), scale.clamp(0.5, 4.));
            }
        });
    }
    pub(in crate::studio) fn reset_tracks(self) {
        self.scales.set(Default::default());
        self.freeze_modes.set(Default::default());
    }
    pub(super) fn toggle_freeze_button(self) {
        let show = !self.show_freeze.get_untracked();
        self.show_freeze.set(show);
        let _ = Storage::set_item(SHOW_FREEZE, show.to_string());
    }
    pub(super) fn freeze_mode(self, channel: &str) -> TrackFreezeMode {
        self.freeze_modes.with_untracked(|modes| {
            modes
                .get(channel)
                .copied()
                .unwrap_or(TrackFreezeMode::PreFader)
        })
    }
    pub(super) fn grid(self) -> Grid {
        Grid {
            first: self.origin.get(),
            quarter: self.quarter.get(),
            width: self.width.get(),
        }
    }
    pub(super) fn shift(self, dx: f32) {
        let ticks = (f64::from(dx) * QUARTER as f64 / f64::from(self.quarter.get_untracked()))
            .round() as i64;
        self.origin
            .set(self.origin.get_untracked().saturating_add_signed(ticks));
    }
    pub(super) fn zoom(self, factor: f32, x: f32) {
        let old = self.quarter.get_untracked();
        let new = (old * factor).clamp(12.5, 800.);
        let delta = (f64::from(x) * (1. / f64::from(old) - 1. / f64::from(new)) * QUARTER as f64)
            .round() as i64;
        self.origin
            .set(self.origin.get_untracked().saturating_add_signed(delta));
        self.quarter.set(new);
    }
}
#[derive(Clone, Copy)]
pub(in crate::studio) struct Grid {
    pub first: u64,
    pub quarter: f32,
    pub width: f32,
}
impl Grid {
    pub fn tick(self, x: f32) -> u64 {
        self.first.saturating_add_signed(self.delta(x))
    }
    pub fn delta(self, dx: f32) -> i64 {
        (f64::from(dx) * QUARTER as f64 / f64::from(self.quarter)).round() as i64
    }
    pub fn x(self, tick: u64) -> f32 {
        ((tick as f64 - self.first as f64) * f64::from(self.quarter) / QUARTER as f64) as f32
    }
    pub fn frame(self, map: &TempoMap, x: f32) -> i64 {
        map.tick_to_frame(self.tick(x), PROJECT_SAMPLE_RATE)
            .unwrap_or_default()
            .min(i64::MAX as u64) as i64
    }
    pub fn clip(self, left: u64, right: u64) -> Option<(f32, f32)> {
        let x = self.x(left).max(0.);
        let end = self.x(right).min(self.width);
        (end > x).then_some((x, end - x))
    }
}

#[derive(Clone, Copy)]
pub(in crate::studio) struct Beat {
    pub tick: u64,
    pub measure: u64,
    pub beat: u8,
}
/// Meter markers start a new measure, even when they interrupt an earlier measure.
pub(in crate::studio) fn beats(grid: Grid, meters: &[TimeSignatureEvent]) -> Vec<Beat> {
    let last = grid.tick(grid.width);
    let mut marks = Vec::new();
    let mut measure = 1;
    for (i, meter) in meters.iter().enumerate() {
        let beat = QUARTER * 4 / u64::from(meter.denominator);
        let numerator = u64::from(meter.numerator);
        let length = beat * numerator;
        let next = meters.get(i + 1).map(|m| m.tick);
        if meter.tick > last {
            break;
        }
        let limit = next.unwrap_or(u64::MAX);
        let mut n = grid.first.saturating_sub(meter.tick).div_ceil(beat);
        let mut tick = meter.tick.saturating_add(n.saturating_mul(beat));
        while tick <= last && tick < limit {
            marks.push(Beat {
                tick,
                measure: measure + n / numerator,
                beat: (n % numerator) as u8 + 1,
            });
            n += 1;
            tick = tick.saturating_add(beat);
        }
        if let Some(next) = next {
            measure += (next - meter.tick).div_ceil(length);
        }
    }
    marks
}

pub(super) fn cycle_gesture(
    g: Grid,
    old: Option<(u64, u64)>,
    x: f32,
    dx: f32,
    beat: u64,
) -> (u64, u64) {
    let snap = |t: u64| t.saturating_add(beat / 2) / beat * beat;
    let position = snap(g.tick(x + dx));
    if let Some((start, end)) = old {
        if (g.x(start) - x).abs() <= 5. {
            return (position.min(end.saturating_sub(beat)), end);
        }
        if (g.x(end) - x).abs() <= 5. {
            return (start, position.max(start + beat));
        }
        if (g.x(start)..g.x(end)).contains(&x) {
            let shifted = snap(start.saturating_add_signed(g.delta(dx)));
            return (shifted, shifted + (end - start));
        }
    }
    let origin = snap(g.tick(x));
    (
        origin.min(position),
        origin.max(position).max(origin.min(position) + beat),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_interrupted_meter_and_scrolled_coordinates_match_region_hits() {
        let grid = Grid {
            first: QUARTER,
            quarter: 50.,
            width: 200.,
        };
        let m = [
            TimeSignatureEvent {
                tick: 0,
                numerator: 4,
                denominator: 4,
            },
            TimeSignatureEvent {
                tick: QUARTER * 3,
                numerator: 3,
                denominator: 8,
            },
        ];
        let marks: Vec<_> = beats(grid, &m)
            .into_iter()
            .map(|b| (grid.x(b.tick) as u32, b.measure, b.beat))
            .collect();
        assert_eq!(
            marks,
            vec![
                (0, 1, 2),
                (50, 1, 3),
                (100, 2, 1),
                (125, 2, 2),
                (150, 2, 3),
                (175, 3, 1),
                (200, 3, 2)
            ]
        );
        assert_eq!(grid.clip(0, 2 * QUARTER), Some((0., 50.)));
        assert_eq!(grid.frame(&TempoMap::default_120_bpm(), 50.), 48000);
    }
    #[test]
    fn cycle_handles_and_moves_snap_to_the_current_beat() {
        let grid = Grid {
            first: 0,
            quarter: 50.,
            width: 400.,
        };
        let q = QUARTER;
        assert_eq!(cycle_gesture(grid, None, 95., -70., q), (q, 2 * q));
        let current = Some((q, q * 4));
        assert_eq!(cycle_gesture(grid, current, 50., 260., q), (q * 3, q * 4));
        assert_eq!(cycle_gesture(grid, current, 200., -210., q), (q, q * 2));
        assert_eq!(
            cycle_gesture(grid, current, 100., 75., q / 2),
            (q * 5 / 2, q * 11 / 2)
        );
    }
}
