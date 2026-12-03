mod commands;
mod grid;
mod scrollbar;
use grid::editor;
mod model;
pub(super) use model::inserted_keys;
mod inspector;
use super::{Edit, Session, Snapshot};
use crate::i18n::{caption, message};
use heron_dsp_runtime::{
    MUSICAL_TICKS_PER_QUARTER,
    protocol::{LiveMidiClip, LiveMidiNote, MidiNoteBatch},
};
use heron_native_ui::palette;
use heron_project_document::midi::MidiNoteChange;
use inspector::inspector;
use nsh_core::prelude::{view as row, *};
use std::{collections::BTreeSet, rc::Rc};

const Q: u64 = MUSICAL_TICKS_PER_QUARTER as u64;
const KEYS_W: f32 = 72.;
const VELOCITY_H: f32 = 110.;
const NAMES: [&str; 12] = [
    "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
];
const SNAPS: [(&str, u64); 15] = [
    ("Off", 1),
    ("1/1", Q * 4),
    ("1/2", Q * 2),
    ("1/2 T", Q * 4 / 3),
    ("1/4", Q),
    ("1/4 T", Q * 2 / 3),
    ("1/8", Q / 2),
    ("1/8 T", Q / 3),
    ("1/16", Q / 4),
    ("1/16 T", Q / 6),
    ("1/32", Q / 8),
    ("1/32 T", Q / 12),
    ("1/64", Q / 16),
    ("1/64 T", Q / 24),
    ("1/1 T", Q * 8 / 3),
];
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Draw,
    Erase,
}
#[derive(Clone, Copy)]
pub(super) struct Roll {
    selected: Signal<BTreeSet<String>>,
    pub(super) open: Signal<BTreeSet<String>>,
    clipboard: Signal<Vec<LiveMidiNote>>,
    tool: Signal<Tool>,
    snap: Signal<usize>,
    quarter: Signal<f32>,
    pub(super) offset: Signal<u64>,
    top: Signal<u8>,
    velocity: Signal<bool>,
    row_height: Signal<f32>,
    cursor_key: Signal<u8>,
    width: Signal<f32>,
    height: Signal<f32>,
    active: Signal<String>,
    focus: ElementRef,
    cursor: Signal<u64>,
}
impl Roll {
    pub(super) fn choose_clip(self, id: &str, additive: bool) -> String {
        let mut set = self.open.get_untracked();
        if additive {
            if !set.insert(id.into()) {
                set.remove(id);
            }
        } else if !set.contains(id) {
            set.clear();
            set.insert(id.into());
        }
        let active = if set.contains(id) {
            id.into()
        } else {
            set.first().cloned().unwrap_or_default()
        };
        self.open.set(set);
        active
    }
    pub(super) fn select_notes(self, notes: BTreeSet<String>) {
        self.selected.set(notes);
    }
    pub(super) fn new() -> Self {
        Self {
            selected: signal(BTreeSet::new()),
            open: signal(BTreeSet::new()),
            clipboard: signal(Vec::new()),
            tool: signal(Tool::Select),
            snap: signal(8),
            quarter: signal(120.),
            offset: signal(0),
            top: signal(64),
            velocity: signal(true),
            row_height: signal(18.),
            cursor_key: signal(60),
            width: signal(800.),
            height: signal(200.),
            active: signal(String::new()),
            focus: element_ref(),
            cursor: signal(0),
        }
    }
    fn step(self) -> u64 {
        SNAPS[self.snap.get_untracked()].1
    }
    fn pick(self, id: &str, extend: bool) {
        self.selected.update(|v| {
            if !extend {
                v.clear();
            }
            if !v.insert(id.into()) && extend {
                v.remove(id);
            }
        });
    }
}
fn pitch(key: u8) -> String {
    let offset =
        if nsh_core::storage::Storage::get_item("midi-center-c").as_deref() != Some("yamaha-c3") {
            1
        } else {
            2
        };
    format!(
        "{}{}",
        NAMES[(key % 12) as usize],
        i16::from(key) / 12 - offset
    )
}
fn notes(clip: &LiveMidiClip) -> &[LiveMidiNote] {
    if let MidiNoteBatch::Inline { notes } = &clip.notes {
        notes
    } else {
        &[]
    }
}
pub(super) fn command(s: &Rc<Session>, name: &str) {
    commands::run(s, name);
}
pub fn view(s: Rc<Session>) -> impl IntoElement {
    let r = s.roll;
    let tools = s.clone();
    let body = s.clone();
    let p = palette();
    let current = s.clone();
    effect(move || {
        let id = current.selected_midi.get();
        if r.active.get_untracked() != id {
            r.active.set(id.clone());
            if !r.open.with_untracked(|open| open.contains(&id)) {
                r.open.set(
                    std::iter::once(id.clone())
                        .filter(|key| !key.is_empty())
                        .collect(),
                );
                r.selected.set(BTreeSet::new());
            }
            if r.open.with_untracked(|open| open.len() == 1)
                && let Some((start, key)) = current.state.with_untracked(|state| {
                    state
                        .as_ref()?
                        .musical
                        .midi_clips
                        .iter()
                        .find(|c| c.id == id)
                        .map(|c| (c.start_tick, notes(c).first().map(|n| n.key)))
                })
            {
                r.offset.set(start);
                r.cursor.set(start);
                if let Some(key) = key {
                    r.top.set(
                        key.saturating_add(
                            (r.height.get_untracked() / r.row_height.get_untracked() / 2.).round()
                                as u8,
                        )
                        .min(127),
                    );
                }
            }
        }
    });
    let focus = s.piano_focus;
    let media = s.media_focus;
    row()
        .element_ref(&r.focus)
        .flex_1()
        .min_h(px(0.))
        .bg(rgb(p.surface))
        .overflow_hidden()
        .focusable(true)
        .on_focus(move || {
            focus.set(true);
            media.set(false);
        })
        .on_press(move || {
            focus.set(true);
            media.set(false);
        })
        .on_key_down(move |e: &KeyEvent| commands::key(&s, e))
        .child(toolbar(tools))
        .child(dynamic(move || {
            let state = body.state.get()?;
            let chosen = body.selected_midi.get();
            let clip = state.musical.midi_clips.iter().find(|c| c.id == chosen);
            Some(
                row()
                    .flex_1()
                    .min_h(px(0.))
                    .flex_row()
                    .overflow_hidden()
                    .child(inspector(body.clone(), &state, clip))
                    .child(editor(body.clone(), &state, clip)),
            )
        }))
}
mod toolbar;
use toolbar::toolbar;
fn round(t: u64, step: u64) -> u64 {
    (t.saturating_add(step / 2) / step) * step
}
