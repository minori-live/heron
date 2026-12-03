use super::{Document, Edit, Session, Snapshot};
use crate::{
    app::action,
    i18n::{formatted, message},
};
use heron_dsp_runtime::{
    protocol::{ControlCommand, ControlResult, MidiRecordingStartConfig},
    tempo::TempoMap,
};
use heron_project_document::{midi::takes::PendingMidiTake, takes::take_id};
use nsh_core::prelude::*;
use std::{collections::BTreeMap, rc::Rc};

mod inputs;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct StoppedMidi {
    ids: Vec<String>,
    events: u64,
    dropped: u64,
}

impl Session {
    pub(crate) fn stop_transport(self: &Rc<Self>) {
        if self.capture.get_untracked().is_some() || !self.midi_capture.get_untracked().is_empty() {
            self.stop_armed();
            return;
        }
        let s = self.clone();
        self.tasks.spawn(async move {
            s.status
                .set(s.audio.transport("stop").await.unwrap_or_else(|e| e));
        });
    }

    pub(super) async fn prepare_midi_group(
        &self,
        doc: &Document,
        state: &Snapshot,
        operation: &str,
        position_frames: u64,
        sample_rate: u32,
    ) -> Result<(Snapshot, Vec<PendingMidiTake>), String> {
        let instruments = state
            .channels
            .iter()
            .filter(|c| {
                c.kind == "instrument" && !state.freezes.iter().any(|f| f.source.channel == c.id)
            })
            .collect::<Vec<_>>();
        let mut tracks: Vec<String> = instruments
            .iter()
            .filter(|c| state.midi_inputs.get(&c.id).is_some_and(|v| v.armed))
            .map(|c| c.id.clone())
            .collect();
        if tracks.is_empty() && !state.inputs.values().any(|v| v.armed) {
            let selected = self.selected.get_untracked();
            if instruments.iter().any(|c| c.id == selected) {
                tracks.push(selected);
            }
        }
        if tracks.is_empty() {
            return Ok((state.clone(), vec![]));
        }
        let map = TempoMap::new(
            state.musical.tempo_events.clone(),
            state.musical.time_signature_events.clone(),
        )
        .map_err(|e| e.to_string())?;
        let start_tick = map
            .frame_to_tick(position_frames, sample_rate)
            .map_err(|e| e.to_string())?;
        let group = take_id(operation);
        let mut reserved = doc
            .edit(
                Edit::ReserveMidiGroup {
                    tracks: tracks.clone(),
                    start_tick,
                },
                state,
                operation.into(),
            )
            .await?;
        let takes = reserved
            .midi_takes
            .iter()
            .filter(|t| t.group == group && !t.placed)
            .cloned()
            .collect::<Vec<_>>();
        if takes.len() != tracks.len() {
            return Err(message("Missing MIDI reservation"));
        }
        self.state.set(Some(reserved.clone()));
        reserved.armed_midi = tracks;
        Ok((reserved, takes))
    }

    pub(super) async fn start_midi_group(&self, takes: &[PendingMidiTake]) -> Result<(), String> {
        if takes.is_empty() {
            return Ok(());
        }
        let config = MidiRecordingStartConfig {
            takes: takes.iter().map(|t| t.recording.clone()).collect(),
        };
        match self
            .audio
            .request(ControlCommand::StartMidiRecording { config })
            .await?
        {
            ControlResult::Accepted => {
                self.midi_capture
                    .set(takes.iter().map(|t| t.id.clone()).collect());
                Ok(())
            }
            _ => Err(message("Could not start MIDI recording")),
        }
    }

    pub(super) async fn drain_midi_group(&self, state: &Snapshot) -> Result<StoppedMidi, String> {
        let ids = self.midi_capture.get_untracked();
        if ids.is_empty() {
            return Ok(StoppedMidi::default());
        }
        let reply = self.audio.request(ControlCommand::StopMidiRecording).await;
        self.midi_capture.set(vec![]);
        let ControlResult::MidiRecordingStopped { recording } = reply? else {
            return Err(message("Could not finalize MIDI recording"));
        };
        let mut events = 0;
        let mut dropped = 0;
        for id in &ids {
            let reserved = state
                .midi_takes
                .iter()
                .find(|t| t.id == *id)
                .ok_or_else(|| message("Missing MIDI reservation"))?;
            let config = &reserved.recording;
            let stopped = recording
                .takes
                .iter()
                .find(|r| {
                    r.clip_id == config.clip_id
                        && r.source_id == config.source_id
                        && r.track_id == config.track_id
                        && r.path == config.path
                })
                .ok_or_else(|| message("Could not finalize MIDI recording"))?;
            events += stopped.event_count;
            dropped += stopped.dropped_events;
        }
        Ok(StoppedMidi {
            ids,
            events,
            dropped,
        })
    }

    pub(super) async fn place_midi_group(
        &self,
        doc: &Document,
        state: &Snapshot,
        captured: StoppedMidi,
    ) -> Result<Snapshot, String> {
        let StoppedMidi {
            ids,
            events,
            dropped,
        } = captured;
        if ids.is_empty() {
            return Ok(state.clone());
        }
        let next = doc
            .edit(Edit::FinishMidiGroup(ids), state, self.next_operation())
            .await?;
        self.status.set(formatted(
            "Recorded {events} MIDI events, {dropped} dropped",
            &[
                ("events", events.to_string()),
                ("dropped", dropped.to_string()),
            ],
        ));
        Ok(next)
    }
    pub(super) async fn abort_midi_group(&self) {
        if !self.midi_capture.get_untracked().is_empty() {
            let _ = self.audio.request(ControlCommand::StopMidiRecording).await;
            self.midi_capture.set(vec![]);
        }
    }
}

pub fn panel(s: Rc<Session>, state: &Snapshot) -> impl IntoElement + use<> {
    let mut panel = view().gap_2().child(inputs::panel(s.clone(), state));
    for issue in &state.midi_take_issues {
        panel = panel.child(text(formatted(
            "Unreadable take journal · {path}",
            &[("path", issue.directory.display().to_string())],
        )));
    }
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for t in state.midi_takes.iter().filter(|t| !t.placed) {
        groups.entry(t.group.clone()).or_default().push(t.clone());
    }
    for (group, takes) in groups {
        let s = s.clone();
        panel = panel.child(dynamic(move || {
            if !s.midi_capture.get().is_empty() || s.busy.get() {
                return None;
            }
            let ids = takes.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
            let ready = ids.clone();
            let recover = s.clone();
            let mut row = view()
                .gap_1()
                .child(text(formatted(
                    "Pending MIDI recording {id} · {count} tracks",
                    &[
                        ("id", group[..8].into()),
                        ("count", takes.len().to_string()),
                    ],
                )))
                .child(action("Recover recording", move || {
                    recover.edit(Edit::FinishMidiGroup(ready.clone()))
                }));
            for t in &takes {
                let key = t.id.clone();
                let id = key.clone();
                let recover = s.clone();
                let discard = s.clone();
                row = row.child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .child(text(t.recording.track_id.clone()))
                        .child(action("Recover take", move || {
                            recover.edit(Edit::FinishMidiGroup(vec![key.clone()]))
                        }))
                        .child(action("Discard take", move || {
                            discard.edit(Edit::DiscardMidiTake(id.clone()))
                        })),
                );
            }
            Some(row)
        }));
    }
    panel
}
