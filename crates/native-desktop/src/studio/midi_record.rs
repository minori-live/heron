use super::{Edit, Session, Snapshot};
use crate::{
    app::action,
    i18n::{formatted, message},
};
use heron_dsp_runtime::{
    protocol::{ControlCommand, ControlResult, MidiRecordingStartConfig},
    tempo::TempoMap,
};
use nsh_core::prelude::*;
use std::rc::Rc;

impl Session {
    pub(crate) fn stop_transport(self: &Rc<Self>) {
        if self.capture.get_untracked().is_some() {
            self.stop_take();
            return;
        }
        let s = self.clone();
        self.tasks.spawn(async move {
            if s.midi_capture.get_untracked().is_some() {
                if let Err(e) = s.finish_midi_capture().await {
                    s.status.set(e);
                }
            } else {
                s.status
                    .set(s.audio.transport("stop").await.unwrap_or_else(|e| e));
            }
        });
    }

    fn start_midi(self: &Rc<Self>, track: String) {
        if self.busy.get_untracked() {
            return;
        }
        let (Some(doc), Some(state)) = (self.document.borrow().clone(), self.state.get_untracked())
        else {
            return;
        };
        let s = self.clone();
        self.busy.set(true);
        self.tasks.spawn(async move {
            let result = async {
                let t = s.audio.host.telemetry();
                if t.sample_rate == 0 {
                    return Err(message("Start audio before recording MIDI"));
                }
                let map = TempoMap::new(
                    state.musical.tempo_events.clone(),
                    state.musical.time_signature_events.clone(),
                )
                .map_err(|e| e.to_string())?;
                let start_tick = map
                    .frame_to_tick(t.position_frames, t.sample_rate)
                    .map_err(|e| e.to_string())?;
                let op = s.next_operation();
                let id = heron_project_document::takes::take_id(&op);
                let reserved = doc
                    .edit(Edit::ReserveMidiTake { track, start_tick }, &state, op)
                    .await?;
                let take = reserved
                    .midi_takes
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or("Missing MIDI reservation")?
                    .recording
                    .clone();
                s.state.set(Some(reserved.clone()));
                let mut armed = reserved;
                armed.armed_midi = Some(take.track_id.clone());
                s.deploy(&doc, &armed).await?;
                let reply = s
                    .audio
                    .request(ControlCommand::StartMidiRecording {
                        config: MidiRecordingStartConfig { takes: vec![take] },
                    })
                    .await;
                if !matches!(reply, Ok(ControlResult::Accepted)) {
                    s.deploy(&doc, &state).await?;
                    return Err(reply
                        .err()
                        .unwrap_or_else(|| message("Could not start MIDI recording")));
                }
                if let Err(e) = s.audio.transport("record").await {
                    let _ = s.audio.request(ControlCommand::StopMidiRecording).await;
                    s.deploy(&doc, &state).await?;
                    return Err(e);
                }
                s.midi_capture.set(Some(id));
                s.status.set(message("Recording MIDI"));
                Ok(())
            }
            .await;
            if let Err(e) = result {
                s.busy.set(false);
                s.status.set(e);
            }
        });
    }

    pub(crate) async fn finish_midi_capture(&self) -> Result<(), String> {
        let Some(id) = self.midi_capture.get_untracked() else {
            return Ok(());
        };
        if self.stopping_capture.replace(true) {
            return Err(message("Finishing recording"));
        }
        let result = async {
            // Drain MIDI while the transport clock still accepts recorded events.
            let result = self.audio.request(ControlCommand::StopMidiRecording).await;
            let stop = self.audio.transport("stop").await;
            let ControlResult::MidiRecordingStopped { recording } = result? else {
                return Err(message("Could not finalize MIDI recording"));
            };
            let doc = self.document.borrow().clone().ok_or("Project is closed")?;
            let state = self.state.get_untracked().ok_or("Project is closed")?;
            let reserved = state
                .midi_takes
                .iter()
                .find(|t| t.id == id)
                .ok_or("Missing MIDI reservation")?;
            let captured = recording
                .takes
                .iter()
                .find(|t| {
                    t.clip_id == reserved.recording.clip_id
                        && t.track_id == reserved.recording.track_id
                        && t.path == reserved.recording.path
                })
                .ok_or("Unexpected MIDI take")?;
            let next = doc
                .edit(Edit::FinishMidiTake(id), &state, self.next_operation())
                .await?;
            self.state.set(Some(next));
            stop?;
            self.status.set(formatted(
                "Recorded {events} MIDI events, {dropped} dropped",
                &[
                    ("events", captured.event_count.to_string()),
                    ("dropped", captured.dropped_events.to_string()),
                ],
            ));
            Ok(())
        }
        .await;
        let document = self.document.borrow().clone();
        let restored = if let (Some(doc), Some(state)) = (document, self.state.get_untracked()) {
            self.deploy(&doc, &state).await
        } else {
            Ok(())
        };
        self.midi_capture.set(None);
        self.stopping_capture.set(false);
        self.busy.set(false);
        result.and(restored)
    }
}

pub fn panel(s: Rc<Session>, state: &Snapshot) -> impl IntoElement + use<> {
    let recorder = s.clone();
    let mut panel = view().gap_2().child(dynamic(move || {
        let recorder = recorder.clone();
        if recorder.midi_capture.get().is_some() {
            return Some(
                action("Stop MIDI recording", move || {
                    let s = recorder.clone();
                    s.tasks.spawn(async move {
                        if let Err(e) = s.finish_midi_capture().await {
                            s.status.set(e);
                        }
                    });
                })
                .into_element(),
            );
        }
        let track = recorder.selected.get();
        let enabled = recorder.state.with(|state| {
            state.as_ref().is_some_and(|d| {
                d.channels
                    .iter()
                    .any(|c| c.id == track && c.kind == "instrument")
            })
        });
        enabled.then(|| {
            action("Record MIDI", move || recorder.start_midi(track.clone())).into_element()
        })
    }));
    for issue in &state.midi_take_issues {
        panel = panel.child(text(formatted(
            "Unreadable take journal · {path}",
            &[("path", issue.directory.display().to_string())],
        )));
    }
    for take in state.midi_takes.iter().filter(|t| !t.placed) {
        let s = s.clone();
        let id = take.id.clone();
        panel = panel.child(dynamic(move || {
            let recover = s.clone();
            let discard = s.clone();
            let key = id.clone();
            let remove = id.clone();
            s.midi_capture.get().is_none().then(|| {
                view()
                    .flex_row()
                    .gap_2()
                    .child(text(formatted(
                        "Pending MIDI take {id}",
                        &[("id", key[..8].into())],
                    )))
                    .child(action("Recover take", move || {
                        recover.edit(Edit::FinishMidiTake(key.clone()))
                    }))
                    .child(action("Discard take", move || {
                        discard.edit(Edit::DiscardMidiTake(remove.clone()))
                    }))
            })
        }));
    }
    panel
}
