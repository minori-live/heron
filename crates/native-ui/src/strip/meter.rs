use super::{local, menu_slot, slot};
use nsh_core::{prelude::*, storage::Storage};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const HOLD: [(&str, f32); 4] = [
    ("800 ms", 0.8),
    ("2 s", 2.),
    ("4 s", 4.),
    ("∞", f32::INFINITY),
];
const RATE: [(&str, f32); 7] = [
    ("Very slow", 4.),
    ("EBU slow", 6.3),
    ("IEC Type II", 8.6),
    ("IEC Type I", 11.8),
    ("Fast", 20.),
    ("Faster", 30.),
    ("Very fast", 50.),
];
const HOLD_KEY: &str = "mixer-meter-hold";
const RATE_KEY: &str = "mixer-meter-return";
struct Preferences {
    hold: AtomicUsize,
    rate: AtomicUsize,
}
fn prefs() -> &'static Preferences {
    static SETTINGS: OnceLock<Preferences> = OnceLock::new();
    SETTINGS.get_or_init(|| {
        let read = |key, default: usize, len| {
            Storage::get_item(key)
                .and_then(|v| v.parse().ok())
                .filter(|n| *n < len)
                .unwrap_or(default)
        };
        Preferences {
            hold: AtomicUsize::new(read(HOLD_KEY, 0, HOLD.len())),
            rate: AtomicUsize::new(read(RATE_KEY, 3, RATE.len())),
        }
    })
}
fn choice(
    key: &'static str,
    entries: &'static [(&str, f32)],
    value: &'static AtomicUsize,
    label: &'static str,
) -> impl IntoElement {
    let selected = signal(value.load(Ordering::Relaxed));
    let error = signal(String::new());
    view()
        .gap_1()
        .child(text(label).text_sm())
        .child(dynamic(move || {
            let (label, rate) = entries[selected.get()];
            let display = if key == RATE_KEY {
                format!("{label} ({rate} dB/s)")
            } else {
                label.into()
            };
            menu_slot(display, move || {
                view()
                    .gap_1()
                    .child(
                        entries
                            .iter()
                            .enumerate()
                            .map(|(index, &(name, rate))| {
                                let display = if key == RATE_KEY {
                                    format!("{name} ({rate} dB/s)")
                                } else {
                                    name.into()
                                };
                                slot(display, move || {
                                    if Storage::set_item(key, index.to_string()).is_ok() {
                                        value.store(index, Ordering::Relaxed);
                                        selected.set(index);
                                        error.set(String::new())
                                    } else {
                                        error.set(
                                            local("Could not save preference", "无法保存设置")
                                                .into(),
                                        )
                                    }
                                })
                            })
                            .collect::<Vec<_>>(),
                    )
                    .into_element()
            })
        }))
        .child(text(move || error.get()).text_xs())
}
pub fn meter_preferences() -> impl IntoElement {
    let p = prefs();
    view()
        .gap_2()
        .child(choice(
            HOLD_KEY,
            &HOLD,
            &p.hold,
            local("Peak hold time", "峰值保持时间"),
        ))
        .child(choice(
            RATE_KEY,
            &RATE,
            &p.rate,
            local("Meter return rate", "电平表回落速度"),
        ))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Reading {
    pub bars: [f32; 2],
    pub peaks: [f32; 2],
    pub clipped: bool,
}
impl Reading {
    pub fn empty() -> Self {
        Self {
            bars: [-90.; 2],
            peaks: [-90.; 2],
            clipped: false,
        }
    }
}
struct Envelope {
    reading: Reading,
    last: Instant,
    peaked: [Instant; 2],
    ignore_clip: bool,
}
impl Envelope {
    fn advance(&mut self, now: Instant, raw: [f32; 2], clipped: bool) -> bool {
        let p = prefs();
        let hold = HOLD[p.hold.load(Ordering::Relaxed)].1;
        let rate = RATE[p.rate.load(Ordering::Relaxed)].1;
        let dt = now.duration_since(self.last).as_secs_f32();
        let mut moving = false;
        for (index, input) in raw.into_iter().enumerate() {
            let input = (20. * input.max(0.).log10()).max(-90.);
            let bar = (self.reading.bars[index] - dt * rate).max(input);
            let peak = self.reading.peaks[index];
            let since = now.duration_since(self.peaked[index]).as_secs_f32();
            let new_peak = if input >= peak {
                self.peaked[index] = now;
                input
            } else {
                let elapsed = (since - hold).clamp(0., dt);
                (peak - rate * elapsed).max(input)
            };
            self.reading.bars[index] = bar;
            self.reading.peaks[index] = new_peak;
            moving |= bar > input || hold.is_finite() && new_peak > input;
        }
        if !clipped {
            self.ignore_clip = false
        }
        self.reading.clipped = clipped && !self.ignore_clip;
        self.last = now;
        moving
    }
}
pub(super) fn display(
    meters: impl Fn() -> (f32, f32, bool) + 'static,
) -> (Signal<Reading>, impl Fn()) {
    let now = Instant::now();
    let env = Rc::new(RefCell::new(Envelope {
        reading: Reading::empty(),
        last: now,
        peaked: [now; 2],
        ignore_clip: false,
    }));
    let reading = signal(Reading::empty());
    let reset = env.clone();
    // Ownership of this effect cancels its decay timer on a new hardware sample or unmount.
    effect(move || {
        let (left, right, clipped) = meters();
        let env = env.clone();
        let advance = move || {
            let mut e = env.borrow_mut();
            let moving = e.advance(Instant::now(), [left, right], clipped);
            reading.set(e.reading);
            moving
        };
        if advance() {
            spawn(async move {
                loop {
                    timer(Duration::from_millis(34)).await;
                    if !advance() {
                        break;
                    }
                }
            });
        }
    });
    (reading, move || {
        let mut e = reset.borrow_mut();
        e.reading.peaks = e.reading.bars;
        e.reading.clipped = false;
        e.ignore_clip = true;
        reading.set(e.reading);
    })
}
