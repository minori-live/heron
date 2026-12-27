use super::{Edit, PROJECT_SAMPLE_RATE, Session, Snapshot};
use heron_dsp_runtime::{protocol::LiveMidiClip, tempo::TempoMap};
use heron_project_document::{AudioClip, midi::MidiPlacement};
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

pub(super) fn playhead_actions(s: &Session, map: &TempoMap, id: &str, midi: bool) -> (bool, bool) {
    s.state
        .with_untracked(|state| {
            let state = state.as_ref()?;
            if midi {
                let tick = super::musical_playhead(s, map)?;
                let targets = s.roll.open.with_untracked(|selection| {
                    split_targets(&state.musical.midi_clips, selection, id, tick)
                });
                Some((
                    !targets.is_empty(),
                    targets.iter().any(|target| target == id),
                ))
            } else {
                let clip = state.clips.iter().find(|c| c.id == id)?;
                let asset = state.assets.iter().find(|a| a.id == clip.asset_id)?;
                let inside =
                    super::inspector::trim_frames(&clip.placement, asset, super::playhead(s)?)
                        .is_some();
                Some((inside, inside))
            }
        })
        .unwrap_or_default()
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
        let Some(region) = &current else {
            return;
        };
        s.viewport.clipboard.set(Some(region.clone()));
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
                "edit.trim-start" | "edit.trim-end" | "edit.reset-fades" => {
                    let Some(asset) = state.assets.iter().find(|a| a.id == c.asset_id) else {
                        return;
                    };
                    use super::inspector::RegionAction;
                    let action = match id {
                        "edit.trim-start" => RegionAction::TrimStart,
                        "edit.trim-end" => RegionAction::TrimEnd,
                        _ => RegionAction::ClearFades,
                    };
                    if let Some(next) = super::inspector::change(action, s, &p, asset)
                        && next != p
                    {
                        s.edit(Edit::Region(c.id, Some(next)));
                    }
                }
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
