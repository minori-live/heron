use super::{Edit, PROJECT_SAMPLE_RATE, Session, Snapshot};
use heron_dsp_runtime::{protocol::LiveMidiClip, tempo::TempoMap};
use heron_project_document::{AudioClip, midi::MidiPlacement};
use nsh_core::{
    element::desktop::{MenuItem, popup_menu_at},
    prelude::ContextMenuEvent,
};
use std::{collections::BTreeSet, rc::Rc};
#[derive(Clone, PartialEq)]
pub(in crate::studio) enum Region {
    Audio(AudioClip),
    Midi(LiveMidiClip),
}

fn interior(clip: &LiveMidiClip, tick: u64) -> bool {
    tick > clip.start_tick && tick - clip.start_tick < clip.length_ticks
}

fn split_targets(
    clips: &[LiveMidiClip],
    selection: &BTreeSet<String>,
    active: &str,
    tick: u64,
) -> Vec<String> {
    let group = selection.contains(active);
    clips
        .iter()
        .filter(|c| (c.id == active || group && selection.contains(&c.id)) && interior(c, tick))
        .map(|c| c.id.clone())
        .collect()
}

pub(super) fn midi_menu(
    s: &Rc<Session>,
    clip: &LiveMidiClip,
    map: Rc<TempoMap>,
) -> impl Fn(&ContextMenuEvent) + use<> {
    let s = s.clone();
    let id = clip.id.clone();
    let track = clip.channel_id.clone();
    move |event| {
        s.selected.set(track.clone());
        s.select_midi_clip(&id, false);
        s.piano_focus.set(false);
        let tick = super::musical_playhead(&s, &map).unwrap_or_default();
        let targets = s
            .state
            .with_untracked(|state| {
                let state = state.as_ref()?;
                Some(s.roll.open.with_untracked(|selection| {
                    split_targets(&state.musical.midi_clips, selection, &id, tick)
                }))
            })
            .unwrap_or_default();
        let trim = targets.contains(&id);
        let item = |label: &str, command: &'static str, enabled: bool| {
            let s = s.clone();
            MenuItem::new(crate::i18n::message(label))
                .disabled(!enabled)
                .on_select(move || run(&s, command))
        };
        drop(popup_menu_at(
            vec![
                item(
                    "Split at playhead",
                    "edit.split-at-playhead",
                    !targets.is_empty(),
                ),
                item("Trim start to playhead", "edit.trim-start", trim),
                item("Trim end to playhead", "edit.trim-end", trim),
                MenuItem::separator(),
                item("Delete", "edit.delete", true),
            ],
            event.page_position,
        ));
    }
}

fn selected(s: &Session, state: &Snapshot) -> Option<Region> {
    state
        .clips
        .iter()
        .find(|c| c.id == s.selected_region.get_untracked())
        .cloned()
        .map(Region::Audio)
        .or_else(|| {
            state
                .musical
                .midi_clips
                .iter()
                .find(|c| c.id == s.selected_midi.get_untracked())
                .cloned()
                .map(Region::Midi)
        })
}
pub(in crate::studio) fn run(s: &Rc<Session>, id: &str) {
    let Some(state) = s.state.get_untracked() else {
        return;
    };
    let Ok(map) = TempoMap::new(
        state.musical.tempo_events.clone(),
        state.musical.time_signature_events.clone(),
    ) else {
        return;
    };
    let frame = super::playhead(s).unwrap_or(0).max(0);
    let tick = map
        .frame_to_tick(frame as u64, PROJECT_SAMPLE_RATE)
        .unwrap_or(0);
    let current = selected(s, &state);
    if matches!(id, "edit.copy" | "edit.cut") {
        s.viewport.clipboard.set(current.clone());
        if id == "edit.copy" {
            return;
        }
    }
    let source = if id == "edit.paste" {
        s.viewport.clipboard.get_untracked()
    } else {
        current
    };
    let Some(src) = source else {
        return;
    };
    let target = s.selected.get_untracked();
    match src {
        Region::Audio(c) => {
            let mut p = c.placement.clone();
            match id {
                "edit.delete" | "edit.cut" => s.edit(Edit::Region(c.id, None)),
                "edit.split-at-playhead" => s.edit(Edit::SplitRegion(c.id, frame)),
                "edit.duplicate" | "edit.paste" => {
                    if id == "edit.paste" {
                        p.start_frame = frame;
                        if state
                            .channels
                            .iter()
                            .any(|ch| ch.id == target && ch.kind == "audio")
                        {
                            p.channel_id = target;
                        }
                    } else if let Some(a) = state.assets.iter().find(|a| a.id == c.asset_id) {
                        p.start_frame = p.start_frame.saturating_add(
                            (u128::from(p.length) * u128::from(PROJECT_SAMPLE_RATE)
                                / u128::from(a.sample_rate)) as i64,
                        );
                    }
                    s.edit(Edit::PasteAudio(c.asset_id, p));
                }
                _ => (),
            }
        }
        Region::Midi(c) => {
            let mut p = MidiPlacement {
                channel_id: c.channel_id.clone(),
                start_tick: c.start_tick,
                source_offset_ticks: c.source_offset_ticks,
                length_ticks: c.length_ticks,
            };
            match id {
                "edit.delete" | "edit.cut" => s.edit(Edit::DeleteMidi(c.id)),
                "edit.trim-start" | "edit.trim-end" if interior(&c, tick) => {
                    let left = tick - p.start_tick;
                    if id == "edit.trim-start" {
                        p.start_tick = tick;
                        p.source_offset_ticks += left;
                        p.length_ticks -= left;
                    } else {
                        p.length_ticks = left;
                    }
                    s.edit(Edit::MidiPlacement {
                        clip: c.id,
                        placement: p,
                    });
                }
                "edit.split-at-playhead" => {
                    let clips = s.roll.open.with_untracked(|selection| {
                        split_targets(&state.musical.midi_clips, selection, &c.id, tick)
                    });
                    if !clips.is_empty() {
                        s.edit(Edit::SplitMidi { clips, tick });
                    }
                }
                "edit.duplicate" | "edit.paste" => {
                    if id == "edit.paste" {
                        p.start_tick = tick;
                        if state.channels.iter().any(|ch| {
                            ch.id == target && ch.id != "metronome" && ch.kind == "instrument"
                        }) {
                            p.channel_id = target;
                        }
                    } else {
                        p.start_tick += p.length_ticks;
                    }
                    s.edit(Edit::CopyMidi(c, p));
                }
                _ => (),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_uses_selected_interiors_even_if_the_active_clip_ends_at_the_playhead() {
        let clip = |id: &str, start_tick| LiveMidiClip {
            id: id.into(),
            channel_id: id.into(),
            start_tick,
            length_ticks: 960,
            source_offset_ticks: 0,
            notes: vec![],
            events: vec![],
        };
        let clips = [
            clip("end", 0),
            clip("one", 120),
            clip("other", 240),
            clip("two", 480),
            clip("start", 960),
        ];
        let selected = ["end", "one", "two", "start"].map(str::to_owned).into();
        assert_eq!(split_targets(&clips, &selected, "end", 960), ["one", "two"]);
        assert_eq!(split_targets(&clips, &selected, "other", 960), ["other"]);
        assert!(split_targets(&clips, &selected, "end", 0).is_empty());
    }
}
