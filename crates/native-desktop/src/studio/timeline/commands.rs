use super::{Edit, PROJECT_SAMPLE_RATE, Session, Snapshot};
use heron_dsp_runtime::{protocol::LiveMidiClip, tempo::TempoMap};
use heron_project_document::{AudioClip, midi::MidiPlacement};
use std::rc::Rc;
#[derive(Clone, PartialEq)]
pub(in crate::studio) enum Region {
    Audio(AudioClip),
    Midi(LiveMidiClip),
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
                "edit.split-at-playhead" => {
                    if tick <= p.start_tick || tick >= p.start_tick + p.length_ticks {
                        return;
                    }
                    let left = tick - p.start_tick;
                    p.start_tick = tick;
                    p.source_offset_ticks += left;
                    p.length_ticks -= left;
                    s.edit(Edit::CopyMidi(c, p, true));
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
                    s.edit(Edit::CopyMidi(c, p, false));
                }
                _ => (),
            }
        }
    }
}
