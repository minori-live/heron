use super::{Edit, Session, action};
use crate::i18n::{caption, message};
use heron_dsp_runtime::tempo::{TempoEvent, TempoMap, TimeSignatureEvent};
use heron_project_document::midi::{KeySignature, MusicalArrangement};
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::studio) enum Lane {
    Tempo,
    Meter,
    Key,
}
#[derive(Clone, Copy)]
pub(in crate::studio) enum Marker {
    Tempo(TempoEvent),
    Meter(TimeSignatureEvent),
    Key(KeySignature),
}
impl Marker {
    pub(in crate::studio) fn tick(self) -> u64 {
        match self {
            Self::Tempo(e) => e.tick,
            Self::Meter(e) => e.tick,
            Self::Key(e) => e.tick,
        }
    }
    pub(in crate::studio) fn value(self) -> String {
        match self {
            Self::Tempo(e) => e.beats_per_minute.to_string(),
            Self::Meter(e) => format!("{}/{}", e.numerator, e.denominator),
            Self::Key(e) => e.fifths.to_string(),
        }
    }
    pub(in crate::studio) fn label(self) -> String {
        match self {
            Self::Tempo(e) => format!("{} BPM", e.beats_per_minute),
            Self::Meter(_) => self.value(),
            Self::Key(e) => {
                let scale = if e.minor {
                    [
                        "A♭", "E♭", "B♭", "F", "C", "G", "D", "A", "E", "B", "F♯", "C♯", "G♯",
                        "D♯", "A♯",
                    ]
                } else {
                    [
                        "C♭", "G♭", "D♭", "A♭", "E♭", "B♭", "F", "C", "G", "D", "A", "E", "B",
                        "F♯", "C♯",
                    ]
                };
                format!(
                    "{} {}",
                    scale[(i16::from(e.fifths) + 7) as usize],
                    message(if e.minor { "Minor" } else { "Major" })
                )
            }
        }
    }
}
pub(in crate::studio) fn markers(lane: Lane, m: &MusicalArrangement) -> Vec<Marker> {
    match lane {
        Lane::Tempo => m.tempo_events.iter().copied().map(Marker::Tempo).collect(),
        Lane::Meter => m
            .time_signature_events
            .iter()
            .copied()
            .map(Marker::Meter)
            .collect(),
        Lane::Key => m
            .key_signature_events
            .iter()
            .copied()
            .map(Marker::Key)
            .collect(),
    }
}
fn replace<T: Copy>(
    items: &[T],
    previous: Option<u64>,
    new: Option<T>,
    tick: impl Fn(&T) -> u64,
) -> Result<Vec<T>, String> {
    if previous == Some(0) && new.as_ref().is_none_or(|e| tick(e) != 0) {
        return Err(message("The first marker must stay at tick 0"));
    }
    let mut points: Vec<T> = items
        .iter()
        .copied()
        .filter(|e| Some(tick(e)) != previous)
        .collect();
    if let Some(new) = new {
        if points.iter().any(|other| tick(other) == tick(&new)) {
            return Err(message("There is already a marker at this tick"));
        }
        points.push(new);
        points.sort_by_key(tick);
    }
    Ok(points)
}
#[derive(Clone, Copy)]
struct Editor {
    tick: Signal<String>,
    value: Signal<String>,
    minor: Signal<bool>,
}
impl Editor {
    fn read(self, lane: Lane) -> Result<Marker, String> {
        let tick = self
            .tick
            .get_untracked()
            .trim()
            .parse()
            .map_err(|_| message("Enter a non-negative tick"))?;
        let v = self.value.get_untracked();
        let bad = || message("Check the marker value");
        Ok(match lane {
            Lane::Tempo => Marker::Tempo(TempoEvent {
                tick,
                beats_per_minute: v
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && *n > 0.)
                    .ok_or_else(bad)?,
            }),
            Lane::Meter => {
                let (n, d) = v.trim().split_once('/').ok_or_else(bad)?;
                Marker::Meter(TimeSignatureEvent {
                    tick,
                    numerator: n.parse().map_err(|_| bad())?,
                    denominator: d.parse().map_err(|_| bad())?,
                })
            }
            Lane::Key => Marker::Key(KeySignature {
                tick,
                fifths: v
                    .trim()
                    .parse::<i8>()
                    .ok()
                    .filter(|n| (-7..=7).contains(n))
                    .ok_or_else(bad)?,
                minor: self.minor.get_untracked(),
            }),
        })
    }
}
pub(in crate::studio) fn edit(
    lane: Lane,
    m: &MusicalArrangement,
    old: Option<u64>,
    new: Option<Marker>,
) -> Result<Edit, String> {
    Ok(match lane {
        Lane::Tempo => Edit::Tempo(
            replace(
                &m.tempo_events,
                old,
                new.and_then(|e| {
                    if let Marker::Tempo(v) = e {
                        Some(v)
                    } else {
                        None
                    }
                }),
                |e| e.tick,
            )?,
            m.time_signature_events.clone(),
        ),
        Lane::Meter => Edit::Tempo(
            m.tempo_events.clone(),
            replace(
                &m.time_signature_events,
                old,
                new.and_then(|e| {
                    if let Marker::Meter(v) = e {
                        Some(v)
                    } else {
                        None
                    }
                }),
                |e| e.tick,
            )?,
        ),
        Lane::Key => Edit::Keys(replace(
            &m.key_signature_events,
            old,
            new.and_then(|e| {
                if let Marker::Key(v) = e {
                    Some(v)
                } else {
                    None
                }
            }),
            |e| e.tick,
        )?),
    })
}
pub(in crate::studio) fn panel(s: Rc<Session>, m: &MusicalArrangement) -> impl IntoElement + use<> {
    let expanded = s.panels.markers;
    let lane = signal(Lane::Tempo);
    let original = signal(Some(0u64));
    let m = Rc::new(m.clone());
    view()
        .gap_2()
        .child(action("Tempo, meter and key", move || {
            expanded.set(!expanded.get_untracked())
        }))
        .child(when(
            move || expanded.get(),
            move || {
                let m = m.clone();
                let session = s.clone();
                view()
                    .gap_2()
                    .child(
                        view().flex_row().gap_1().child(
                            [
                                (Lane::Tempo, "Tempo"),
                                (Lane::Meter, "Time signature"),
                                (Lane::Key, "Key signature"),
                            ]
                            .into_iter()
                            .map(|(kind, name)| {
                                action(name, move || {
                                    original.set(Some(0));
                                    lane.set(kind);
                                })
                            })
                            .collect::<Vec<_>>(),
                        ),
                    )
                    .child(dynamic(move || {
                        let kind = lane.get();
                        let ticks = markers(kind, &m);
                        let old = original.get();
                        let at =
                            TempoMap::new(m.tempo_events.clone(), m.time_signature_events.clone())
                                .ok()
                                .and_then(|map| {
                                    super::super::timeline::musical_playhead(&session, &map)
                                })
                                .unwrap_or(0);
                        let point = ticks
                            .iter()
                            .copied()
                            .rev()
                            .find(|v| v.tick() <= old.unwrap_or(at))?;
                        let inputs = Editor {
                            tick: signal(old.unwrap_or(at).to_string()),
                            value: signal(point.value()),
                            minor: signal(matches!(point,Marker::Key(k) if k.minor)),
                        };
                        let choices = ticks
                            .into_iter()
                            .map(|e| {
                                let t = e.tick();
                                action(format!("{t}  {}", e.label()), move || original.set(Some(t)))
                            })
                            .collect::<Vec<_>>();
                        let run = session.clone();
                        let snapshot = m.clone();
                        let remove = session.clone();
                        let previous = m.clone();
                        let value_label = match kind {
                            Lane::Tempo => "BPM",
                            Lane::Meter => "Time signature",
                            Lane::Key => "Fifths (−7 to +7)",
                        };
                        let field = |label, value: Signal<String>| {
                            view()
                                .flex_row()
                                .gap_1()
                                .items_center()
                                .child(caption(label))
                                .child(
                                    input()
                                        .label(message(label))
                                        .w(px(90.))
                                        .bg(rgb(0x344354))
                                        .value(value)
                                        .on_change(move |v: &str| value.set(v.to_owned())),
                                )
                        };
                        Some(
                            view()
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap_1()
                                        .child(choices)
                                        .child(action("New marker", move || original.set(None))),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap_2()
                                        .items_center()
                                        .child(field("Tick", inputs.tick))
                                        .child(field(value_label, inputs.value))
                                        .child((kind == Lane::Key).then(|| {
                                            dynamic(move || {
                                                action(
                                                    if inputs.minor.get() {
                                                        "Minor"
                                                    } else {
                                                        "Major"
                                                    },
                                                    move || {
                                                        inputs
                                                            .minor
                                                            .set(!inputs.minor.get_untracked())
                                                    },
                                                )
                                            })
                                        }))
                                        .child(action("Apply marker", move || {
                                            match inputs
                                                .read(kind)
                                                .and_then(|e| edit(kind, &snapshot, old, Some(e)))
                                            {
                                                Ok(cmd) => run.edit(cmd),
                                                Err(err) => run.status.set(err),
                                            }
                                        }))
                                        .child(old.filter(|n| *n != 0).map(|_| {
                                            action("Remove marker", move || {
                                                match edit(kind, &previous, old, None) {
                                                    Ok(cmd) => remove.edit(cmd),
                                                    Err(e) => remove.status.set(e),
                                                }
                                            })
                                        })),
                                ),
                        )
                    }))
            },
        ))
}
