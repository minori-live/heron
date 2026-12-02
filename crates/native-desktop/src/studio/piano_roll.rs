use std::rc::Rc;

use heron_dsp_runtime::{
    MUSICAL_TICKS_PER_QUARTER,
    protocol::{LiveMidiClip, LiveMidiNote, MidiNoteBatch},
    tempo::TempoMap,
};
use heron_project_document::midi::{MidiNoteChange, MidiPlacement};
use nsh_base::button;
use nsh_core::prelude::{view as container, *};

use super::{Edit, Session, Snapshot, action};

const COLUMNS: u64 = 16;
const KEYS: [&str; 12] = [
    "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
];

#[derive(Clone, Copy)]
struct Selection {
    clip: Signal<String>,
    note: Signal<String>,
    page: Signal<u64>,
    base: Signal<u8>,
    step: Signal<u64>,
}

pub fn view(session: Rc<Session>) -> impl IntoElement {
    let selection = Selection {
        clip: signal(String::new()),
        note: signal(String::new()),
        page: signal(0),
        base: signal(60),
        step: signal(u64::from(MUSICAL_TICKS_PER_QUARTER) / 4),
    };
    dynamic(move || {
        let state = session.state.get()?;
        let selected = session.selected.get();
        let add = session.clone();
        let has_instrument = state
            .channels
            .iter()
            .any(|c| c.id == selected && c.kind == "instrument");
        if !has_instrument && state.musical.midi_clips.is_empty() {
            return None;
        }
        let position = TempoMap::new(
            state.musical.tempo_events.clone(),
            state.musical.time_signature_events.clone(),
        )
        .ok()?;
        let mut root = container().gap_2().child(
            container()
                .flex_row()
                .gap_2()
                .items_center()
                .child(crate::i18n::caption("Piano roll").text_lg())
                .child(has_instrument.then(|| {
                    action("New MIDI region", move || {
                        let clock = add.audio.host.telemetry();
                        let start = position
                            .frame_to_tick(clock.position_frames, clock.sample_rate)
                            .unwrap_or(0);
                        let meter = position
                            .time_signature_events()
                            .iter()
                            .rev()
                            .find(|e| e.tick <= start);
                        let length = meter.map_or(3840, |m| {
                            u64::from(MUSICAL_TICKS_PER_QUARTER) * 4 * u64::from(m.numerator)
                                / u64::from(m.denominator)
                        });
                        add.edit(Edit::NewMidiClip {
                            channel: selected.clone(),
                            start,
                            length,
                        });
                    })
                })),
        );
        let clips = &state.musical.midi_clips;
        let key = selection.clip.get();
        if let Some(clip) = clips.iter().find(|c| c.id == key).or_else(|| clips.first()) {
            let choices = clips
                .iter()
                .map(|c| {
                    let label = state
                        .channels
                        .iter()
                        .find(|ch| ch.id == c.channel_id)
                        .map_or(&c.channel_id, |ch| &ch.name);
                    let id = c.id.clone();
                    action(
                        format!(
                            "{}{} · {} ticks",
                            if c.id == clip.id { "✓ " } else { "" },
                            label,
                            c.start_tick
                        ),
                        move || {
                            selection.clip.set(id.clone());
                            selection.note.set(String::new());
                            selection.page.set(0);
                        },
                    )
                })
                .collect::<Vec<_>>();
            root = root
                .child(container().flex_row().gap_2().child(choices))
                .child(region_panel(&session, &state, clip, selection));
        }
        Some(root)
    })
}

fn pitch_name(key: u8) -> String {
    format!("{}{}", KEYS[usize::from(key % 12)], i16::from(key) / 12 - 1)
}

fn region_panel(
    session: &Rc<Session>,
    state: &Snapshot,
    clip: &LiveMidiClip,
    s: Selection,
) -> impl IntoElement {
    let ids = state
        .musical
        .note_ids
        .get(&clip.id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let notes = match &clip.notes {
        MidiNoteBatch::Inline { notes } => notes.as_slice(),
        _ => &[],
    };
    let selected = s.note.get();
    let step = s.step.get();
    let page_size = COLUMNS * step;
    let page_limit = clip.length_ticks.saturating_sub(1) / page_size;
    let page = s.page.get().min(page_limit);
    let first = clip.source_offset_ticks + page * page_size;
    let base = s.base.get().min(116);
    let mut cells = vec![Vec::new(); (12 * COLUMNS) as usize];
    for (note, id) in notes.iter().zip(ids) {
        let end = note.start_tick.saturating_add(note.duration_ticks);
        if !(base..base + 12).contains(&note.key)
            || end <= first
            || note.start_tick >= first + page_size
        {
            continue;
        }
        let row = u64::from(note.key - base) * COLUMNS;
        let left = note.start_tick.saturating_sub(first) / step;
        let right = ((end - first).div_ceil(step)).min(COLUMNS);
        for column in left..right {
            cells[(row + column) as usize].push((id.as_str(), note));
        }
    }
    let mut rows = Vec::new();
    for key in (base..base + 12).rev() {
        let mut row = container()
            .flex_row()
            .items_center()
            .child(text(pitch_name(key)).text_sm().w(px(42.)));
        for column in 0..COLUMNS {
            let start = first + column * step;
            let sounding = &cells[(u64::from(key - base) * COLUMNS + column) as usize];
            let outside = start >= clip.source_offset_ticks + clip.length_ticks;
            let active = sounding.iter().any(|(id, _)| *id == selected);
            let color = if outside {
                0x151b20
            } else if active {
                0xf2bd69
            } else if !sounding.is_empty() {
                0x77cbbb
            } else if column % 4 == 0 {
                0x435363
            } else if KEYS[usize::from(key % 12)].ends_with('♯') {
                0x26313a
            } else {
                0x34424d
            };
            let next = if sounding.is_empty() {
                None
            } else {
                let i = sounding
                    .iter()
                    .position(|(id, _)| *id == selected)
                    .map_or(0, |n| (n + 1) % sounding.len());
                Some(sounding[i].0.to_owned())
            };
            let add = session.clone();
            let clip_id = clip.id.clone();
            let duration =
                step.min((clip.source_offset_ticks + clip.length_ticks).saturating_sub(start));
            let cell = button()
                .w(px(28.))
                .h(px(16.))
                .mr(px(1.))
                .mb(px(1.))
                .bg(rgb(color))
                .disabled(outside)
                .accessibility_label(format!("{} at tick {}", pitch_name(key), start))
                .on_press(move || {
                    if let Some(id) = &next {
                        s.note.set(id.clone());
                    } else if duration > 0 {
                        let note = LiveMidiNote {
                            start_tick: start,
                            duration_ticks: duration,
                            key,
                            channel: 0,
                            velocity: 100,
                            release_velocity: 0,
                        };
                        add.edit(Edit::MidiNote {
                            clip: clip_id.clone(),
                            change: MidiNoteChange::Insert(note),
                        });
                    }
                });
            if let Some((id, original)) = sounding
                .iter()
                .find(|(id, _)| *id == selected)
                .or(sounding.first())
            {
                let editor = session.clone();
                let clip_id = clip.id.clone();
                let (id, original) = (id.to_string(), (*original).clone());
                row = row.child(
                    container()
                        .on_pan_end(move |e: &PanEvent| {
                            if e.cancelled {
                                return;
                            }
                            let mut note = original.clone();
                            let steps = (e.translation.x.0 / 29.0).round() as i64;
                            let keys = (e.translation.y.0 / 17.0).round() as i32;
                            note.start_tick = note
                                .start_tick
                                .saturating_add_signed(steps.saturating_mul(step as i64));
                            note.key =
                                (i32::from(note.key).saturating_sub(keys)).clamp(0, 127) as u8;
                            if note != original {
                                s.note.set(id.clone());
                                editor.edit(Edit::MidiNote {
                                    clip: clip_id.clone(),
                                    change: MidiNoteChange::Replace {
                                        id: id.clone(),
                                        note,
                                    },
                                });
                            }
                        })
                        .child(cell),
                );
            } else {
                row = row.child(cell);
            }
        }
        rows.push(row);
    }
    let mut content = container()
        .gap_2()
        .child(
            container()
                .flex_row()
                .gap_2()
                .items_center()
                .child(action("Earlier", move || {
                    s.page.set(page.saturating_sub(1))
                }))
                .child(text(crate::i18n::formatted(
                    "Ticks {start}–{end}",
                    &[
                        ("start", first.to_string()),
                        (
                            "end",
                            (first + page_size)
                                .min(clip.source_offset_ticks + clip.length_ticks)
                                .to_string(),
                        ),
                    ],
                )))
                .child(action("Later", move || {
                    s.page.set((page + 1).min(page_limit))
                }))
                .child(action("Octave −", move || {
                    s.base.set(base.saturating_sub(12))
                }))
                .child(action("Octave +", move || s.base.set((base + 12).min(116))))
                .child(action(
                    crate::i18n::formatted(
                        "Grid 1/{division}",
                        &[("division", (3840 / step).to_string())],
                    ),
                    move || {
                        s.step.set(match step {
                            60 => 960,
                            120 => 60,
                            240 => 120,
                            480 => 240,
                            _ => 480,
                        });
                        s.page.set(0);
                    },
                )),
        )
        .child(container().child(rows))
        .child(placement_controls(session, state, clip, step));
    if let Some((note, id)) = notes.iter().zip(ids).find(|(_, id)| **id == selected) {
        content = content.child(note_controls(session, clip, note, id, step));
    }
    content
}

#[derive(Copy, Clone)]
enum RegionAction {
    Earlier,
    Later,
    TrimStart,
    ExtendStart,
    TrimEnd,
    ExtendEnd,
}

fn placement_controls(
    session: &Rc<Session>,
    state: &Snapshot,
    clip: &LiveMidiClip,
    step: u64,
) -> impl IntoElement {
    let initial = MidiPlacement {
        channel_id: clip.channel_id.clone(),
        start_tick: clip.start_tick,
        source_offset_ticks: clip.source_offset_ticks,
        length_ticks: clip.length_ticks,
    };
    let mut row = container()
        .flex_row()
        .gap_2()
        .items_center()
        .child(crate::i18n::caption("Region"));
    for (label, action_kind) in [
        ("Move ←", RegionAction::Earlier),
        ("Move →", RegionAction::Later),
        ("Trim start", RegionAction::TrimStart),
        ("Extend start", RegionAction::ExtendStart),
        ("Trim end", RegionAction::TrimEnd),
        ("Extend end", RegionAction::ExtendEnd),
    ] {
        let session = session.clone();
        let id = clip.id.clone();
        let initial = initial.clone();
        row = row.child(action(label, move || {
            let mut p = initial.clone();
            match action_kind {
                RegionAction::Earlier => p.start_tick = p.start_tick.saturating_sub(step),
                RegionAction::Later => p.start_tick = p.start_tick.saturating_add(step),
                RegionAction::TrimStart => {
                    let d = step.min(p.length_ticks - 1);
                    p.start_tick += d;
                    p.source_offset_ticks += d;
                    p.length_ticks -= d;
                }
                RegionAction::ExtendStart => {
                    let d = step.min(p.start_tick).min(p.source_offset_ticks);
                    p.start_tick -= d;
                    p.source_offset_ticks -= d;
                    p.length_ticks += d;
                }
                RegionAction::TrimEnd => {
                    p.length_ticks = p.length_ticks.saturating_sub(step).max(1)
                }
                RegionAction::ExtendEnd => p.length_ticks = p.length_ticks.saturating_add(step),
            }
            if initial != p {
                session.edit(Edit::MidiPlacement {
                    clip: id.clone(),
                    placement: p,
                });
            }
        }));
    }
    let selected = session.selected.get();
    if let Some(channel) = state
        .channels
        .iter()
        .find(|c| c.id == selected && c.kind == "instrument" && c.id != clip.channel_id)
    {
        let mut new_placement = initial;
        new_placement.channel_id = channel.id.clone();
        let edit = session.clone();
        let id = clip.id.clone();
        row = row.child(action(
            crate::i18n::formatted("Move to {track}", &[("track", channel.name.clone())]),
            move || {
                edit.edit(Edit::MidiPlacement {
                    clip: id.clone(),
                    placement: new_placement.clone(),
                });
            },
        ));
    }
    row
}

#[derive(Copy, Clone)]
enum NoteAction {
    Earlier,
    Later,
    Lower,
    Raise,
    Shorten,
    Lengthen,
    Softer,
    Louder,
    Delete,
}

fn note_controls(
    session: &Rc<Session>,
    clip: &LiveMidiClip,
    note: &LiveMidiNote,
    id: &str,
    step: u64,
) -> impl IntoElement {
    let mut row = container().gap_2().child(text(crate::i18n::formatted(
        "{pitch} · tick {start} · {length} ticks · velocity {velocity}",
        &[
            ("pitch", pitch_name(note.key)),
            ("start", note.start_tick.to_string()),
            ("length", note.duration_ticks.to_string()),
            ("velocity", note.velocity.to_string()),
        ],
    )));
    let mut tools = container().flex_row().gap_2();
    for (label, action_kind) in [
        ("Earlier", NoteAction::Earlier),
        ("Later", NoteAction::Later),
        ("Pitch −", NoteAction::Lower),
        ("Pitch +", NoteAction::Raise),
        ("Shorter", NoteAction::Shorten),
        ("Longer", NoteAction::Lengthen),
        ("Velocity −", NoteAction::Softer),
        ("Velocity +", NoteAction::Louder),
        ("Delete", NoteAction::Delete),
    ] {
        let session = session.clone();
        let clip = clip.id.clone();
        let id = id.to_owned();
        let note = note.clone();
        tools = tools.child(action(label, move || {
            let mut updated = note.clone();
            match action_kind {
                NoteAction::Earlier => updated.start_tick = updated.start_tick.saturating_sub(step),
                NoteAction::Later => updated.start_tick = updated.start_tick.saturating_add(step),
                NoteAction::Lower => updated.key = updated.key.saturating_sub(1),
                NoteAction::Raise => updated.key = (updated.key + 1).min(127),
                NoteAction::Shorten => {
                    updated.duration_ticks = updated.duration_ticks.saturating_sub(step).max(1)
                }
                NoteAction::Lengthen => {
                    updated.duration_ticks = updated.duration_ticks.saturating_add(step)
                }
                NoteAction::Softer => updated.velocity = updated.velocity.saturating_sub(1).max(1),
                NoteAction::Louder => updated.velocity = (updated.velocity + 1).min(127),
                NoteAction::Delete => {
                    session.edit(Edit::MidiNote {
                        clip: clip.clone(),
                        change: MidiNoteChange::Delete { id: id.clone() },
                    });
                    return;
                }
            }
            if updated != note {
                session.edit(Edit::MidiNote {
                    clip: clip.clone(),
                    change: MidiNoteChange::Replace {
                        id: id.clone(),
                        note: updated,
                    },
                });
            }
        }));
    }
    row = row.child(tools);
    row
}
