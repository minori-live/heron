use super::{Edit, LiveMidiNote, MidiNoteChange, Session, model, round};
use nsh_core::prelude::*;
use std::{collections::BTreeMap, rc::Rc};
type Edits = BTreeMap<String, Vec<MidiNoteChange>>;
#[derive(Clone, Copy)]
pub(super) enum Change {
    Move(i64, i16),
    Length(i64),
    TrimStart(i64),
    Velocity(i16),
    Field(&'static str, u64),
    Quantize,
}
pub(super) fn drag(s: &Rc<Session>, clip: &str, id: &str, change: Change) {
    let key = model::key(clip, id);
    if !s.roll.selected.with_untracked(|v| v.contains(&key)) {
        s.roll.pick(&key, false);
    }
    s.selected_midi.set(clip.into());
    s.piano_focus.set(true);
    s.roll.focus.focus();
    transform(s, change);
}
fn submit(s: &Rc<Session>, changes: Edits) {
    if changes.is_empty() {
        return;
    }
    let groups = s
        .state
        .with_untracked(|state| state.as_ref().map(|snap| model::plan(snap, changes)));
    if let Some(groups) = groups.filter(|g| !g.is_empty()) {
        s.edit(Edit::NoteGroups(groups));
    }
}
pub(super) fn create(s: &Rc<Session>, clip: String, note: LiveMidiNote) {
    submit(
        s,
        BTreeMap::from([(clip, vec![MidiNoteChange::Insert(note)])]),
    );
}
pub(super) fn transform(s: &Rc<Session>, change: Change) {
    let Some(state) = s.state.get_untracked() else {
        return;
    };
    let r = s.roll;
    let select = r.selected.get_untracked();
    let step = r.step();
    let mut changes = Edits::new();
    for item in model::visible(
        &state,
        &r.open.get_untracked(),
        &s.selected_midi.get_untracked(),
    ) {
        if !select.contains(&item.key()) {
            continue;
        }
        let mut n = item.note.clone();
        n.start_tick = item.tick();
        let original = n.clone();
        match change {
            Change::Move(dx, dy) => {
                if dx != 0 {
                    n.start_tick = round(n.start_tick.saturating_add_signed(dx), step);
                }
                n.key = (i16::from(n.key) + dy).clamp(0, 127) as u8;
            }
            Change::TrimStart(dx) => {
                let end = n.start_tick.saturating_add(n.duration_ticks);
                n.start_tick =
                    round(n.start_tick.saturating_add_signed(dx), step).min(end.saturating_sub(1));
                n.duration_ticks = end - n.start_tick;
            }
            Change::Length(dx) => {
                n.duration_ticks = round(n.duration_ticks.saturating_add_signed(dx), step).max(1)
            }
            Change::Velocity(d) => n.velocity = (i16::from(n.velocity) + d).clamp(1, 127) as u8,
            Change::Quantize => n.start_tick = round(n.start_tick, step),
            Change::Field(field, val) => match field {
                "Pitch" => n.key = val.min(127) as u8,
                "Start" => n.start_tick = val,
                "Duration" => n.duration_ticks = val.max(1),
                "Channel" => n.channel = val.clamp(1, 16) as u8 - 1,
                "Velocity" => n.velocity = val.clamp(1, 127) as u8,
                "Release" => n.release_velocity = val.min(127) as u8,
                _ => continue,
            },
        }
        if n != original {
            changes
                .entry(item.clip.id.clone())
                .or_default()
                .push(MidiNoteChange::Replace {
                    id: item.id.clone(),
                    note: n,
                });
        }
    }
    submit(s, changes);
}
pub(super) fn key(s: &Rc<Session>, e: &KeyEvent) {
    let key = e.key.to_lowercase();
    let meta = e.modifiers.ctrl || e.modifiers.cmd;
    match (key.as_str(), meta) {
        ("z", true) => s.edit(if e.modifiers.shift {
            Edit::Redo
        } else {
            Edit::Undo
        }),
        ("a", true) => run(s, "select-all"),
        ("c", true) => run(s, "copy"),
        ("x", true) => run(s, "cut"),
        ("v", true) => run(s, "paste"),
        ("d", true) => run(s, "duplicate"),
        ("backspace" | "delete", false) => run(s, "delete"),
        ("q", false) => run(s, "quantize"),
        ("escape", false) => s.roll.selected.set(Default::default()),
        ("arrowup" | "arrowdown", false) => transform(
            s,
            Change::Move(
                0,
                (if key == "arrowup" { 1 } else { -1 }) * (if e.modifiers.shift { 12 } else { 1 }),
            ),
        ),
        ("arrowleft" | "arrowright", false) => {
            let d = (if key == "arrowleft" { -1 } else { 1 }) * s.roll.step() as i64;
            transform(
                s,
                if e.modifiers.alt {
                    Change::Length(d)
                } else {
                    Change::Move(d, 0)
                },
            );
        }
        _ => (),
    }
}
pub(super) fn run(s: &Rc<Session>, name: &str) {
    let active = s.selected_midi.get_untracked();
    let r = s.roll;
    if active.is_empty() {
        return;
    }
    let Some(st) = s.state.get_untracked() else {
        return;
    };
    let open = r.open.get_untracked();
    let visible = model::visible(&st, &open, &active);
    let select = r.selected.get_untracked();
    if name == "select-all" {
        r.selected
            .set(visible.iter().map(model::Item::key).collect());
        return;
    }
    let selection = visible
        .iter()
        .filter(|n| select.contains(&n.key()))
        .collect::<Vec<_>>();
    match name {
        "quantize" => transform(s, Change::Quantize),
        "duplicate" => {
            let Some(first) = selection.iter().map(|i| i.tick()).min() else {
                return;
            };
            let end = selection
                .iter()
                .map(|i| i.tick() + i.note.duration_ticks)
                .max()
                .unwrap_or(first);
            let step = if r.step() == 1 {
                super::Q * 4
            } else {
                r.step()
            };
            let delta = (end - first).div_ceil(step).max(1) * step;
            let mut edits = Edits::new();
            for i in selection {
                let mut n = i.note.clone();
                n.start_tick = i.tick() + delta;
                edits
                    .entry(i.clip.id.clone())
                    .or_default()
                    .push(MidiNoteChange::Insert(n));
            }
            submit(s, edits);
        }
        "delete" | "copy" | "cut" => {
            let Some(first) = selection.iter().map(|i| i.tick()).min() else {
                return;
            };
            if name != "delete" {
                let copied = selection
                    .iter()
                    .map(|i| {
                        let mut n = i.note.clone();
                        n.start_tick = i.tick() - first;
                        n
                    })
                    .collect::<Vec<_>>();
                if let Ok(data) = serde_json::to_string(&copied) {
                    drop(set_clipboard(format!("Heron MIDI notes\n{data}")));
                }
                r.clipboard.set(copied);
            }
            if name != "copy" {
                let mut edits = Edits::new();
                for i in selection {
                    edits
                        .entry(i.clip.id.clone())
                        .or_default()
                        .push(MidiNoteChange::Delete { id: i.id.clone() });
                }
                submit(s, edits);
            }
        }
        "paste" => {
            let s = s.clone();
            s.tasks.spawn(async move {
                let text = clipboard_string().await;
                let notes = if text.is_empty() {
                    r.clipboard.get_untracked()
                } else if let Some(json) = text.strip_prefix("Heron MIDI notes\n") {
                    serde_json::from_str(json).unwrap_or_default()
                } else {
                    return;
                };
                if notes.is_empty() {
                    return;
                }
                let tick = r.cursor.get_untracked();
                submit(
                    &s,
                    BTreeMap::from([(
                        active,
                        notes
                            .into_iter()
                            .map(|mut n| {
                                n.start_tick = tick.saturating_add(n.start_tick);
                                MidiNoteChange::Insert(n)
                            })
                            .collect(),
                    )]),
                );
            });
        }
        _ => (),
    }
}
