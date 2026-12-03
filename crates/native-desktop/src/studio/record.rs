use super::{Document, Edit, Session, Snapshot};
use crate::{app::action, arrangement};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_project_document::takes::take_id;
use nsh_core::prelude::*;
use std::{path::PathBuf, rc::Rc};

pub(super) mod application;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Capture {
    audio_ids: Vec<String>,
    audio_path: Option<PathBuf>,
}

fn targets(state: &Snapshot, selected: &str) -> Vec<(String, u16)> {
    let available = state
        .channels
        .iter()
        .filter(|c| c.kind == "audio" && !state.freezes.iter().any(|f| f.source.channel == c.id));
    let explicit =
        state.inputs.values().any(|i| i.armed) || state.midi_inputs.values().any(|i| i.armed);
    available
        .filter_map(|c| {
            let input = state.inputs.get(&c.id).cloned().unwrap_or_default();
            (input.armed || (!explicit && c.id == selected))
                .then(|| (c.id.clone(), if input.stereo { 2 } else { 1 }))
        })
        .collect()
}

impl Session {
    pub(super) fn start_armed(self: &Rc<Self>) {
        if self.busy.get_untracked() {
            return;
        }
        let (Some(doc), Some(state)) = (self.document.borrow().clone(), self.state.get_untracked())
        else {
            return;
        };
        self.busy.set(true);
        let s = self.clone();
        self.tasks.spawn(async move {
            match s.begin_capture(&doc, &state).await {
                Ok(capture) => {
                    s.capture.set(Some(capture));
                    s.status.set(crate::i18n::message("Recording input"));
                }
                Err(e) => {
                    if let Ok(state) = doc.snapshot().await {
                        s.state.set(Some(state));
                    }
                    s.busy.set(false);
                    s.status.set(e);
                }
            }
        });
    }

    pub(super) async fn begin_capture(
        &self,
        doc: &Document,
        state: &Snapshot,
    ) -> Result<Capture, String> {
        self.apply_pending_seek().await?;
        let ControlResult::TransportSnapshot { transport: frame } = self
            .audio
            .request(ControlCommand::TransportSnapshot)
            .await?
        else {
            return Err("Could not read the transport position".into());
        };
        if frame.sample_rate == 0 {
            return Err("Start the input device before recording".into());
        }
        let position =
            u64::try_from(frame.position_frames).map_err(|_| "Invalid recording position")?;
        let start = i64::try_from(
            u128::from(position) * u128::from(arrangement::PROJECT_SAMPLE_RATE)
                / u128::from(frame.sample_rate),
        )
        .map_err(|_| "Recording position is out of range")?;
        let time_reference = frame.position_frames;
        let tracks = targets(state, &self.selected.get_untracked());
        application::check_sources(self, state, &tracks).await?;
        let operation = self.next_operation();
        let key = take_id(&operation);
        let mut reserved = if tracks.is_empty() {
            state.clone()
        } else {
            doc.edit(
                Edit::ReserveAudioGroup {
                    tracks: tracks.clone(),
                    start,
                    rate: frame.sample_rate,
                    precision: crate::preferences::options::Options::read()
                        .map_err(|e| e.to_string())?
                        .recording_precision(),
                },
                state,
                operation.clone(),
            )
            .await?
        };
        self.state.set(Some(reserved.clone()));
        let audio: Vec<_> = reserved
            .takes
            .iter()
            .filter(|t| t.take.id == key || t.take.capture.as_ref().is_some_and(|g| g.group == key))
            .cloned()
            .collect();
        if audio.len() != tracks.len() || audio.iter().any(|t| t.placed) {
            return Err("Recording reservation was lost".into());
        }
        let config = audio
            .first()
            .map(|take| {
                take.recording_config(time_reference)
                    .map_err(|e| e.to_string())
            })
            .transpose()?;
        let audio_path = audio.first().map(|t| t.capture_path.clone());
        if let Some(path) = &audio_path
            && path.try_exists().map_err(|e| e.to_string())?
        {
            return Err("Recover the existing take before recording".into());
        }
        let (next, midi) = self
            .prepare_midi_group(doc, &reserved, &operation, position, frame.sample_rate)
            .await?;
        if midi.is_empty() && audio.is_empty() {
            return Err("Arm an audio or instrument track before recording".into());
        }
        reserved = next;
        self.state.set(Some(reserved.clone()));
        reserved.armed_audio = tracks;
        self.deploy(doc, &reserved).await?;
        let mut audio_started = false;
        let activation = async {
            if let Some(config) = config {
                if !matches!(
                    self.audio
                        .request(ControlCommand::StartRecording { config })
                        .await?,
                    ControlResult::Accepted
                ) {
                    return Err("Recorder did not acknowledge the take".into());
                }
                audio_started = true;
            }
            if !midi.is_empty() {
                self.start_midi_group(&midi).await?;
            }
            self.audio
                .transport(if self.count_in.get_untracked() {
                    "record-count-in"
                } else {
                    "record"
                })
                .await
                .map(|_| ())
        }
        .await;
        if let Err(error) = activation {
            self.abort_midi_group().await;
            if audio_started {
                let _ = self.audio.request(ControlCommand::StopRecording).await;
            }
            reserved.armed_audio.clear();
            reserved.armed_midi.clear();
            self.state.set(Some(reserved.clone()));
            if let Err(restore) = self.deploy(doc, &reserved).await {
                return Err(format!("{error}. Could not restore playback: {restore}"));
            }
            return Err(error);
        }
        Ok(Capture {
            audio_ids: audio.into_iter().map(|t| t.take.id).collect(),
            audio_path,
        })
    }

    pub(super) fn stop_armed(self: &Rc<Self>) {
        let s = self.clone();
        self.tasks.spawn(async move {
            if let Err(e) = s.finish_capture().await {
                s.status.set(e);
            }
        });
    }

    pub(crate) async fn finish_capture(&self) -> Result<(), String> {
        let Some(capture) = self.capture.get_untracked() else {
            return Ok(());
        };
        if self.stopping_capture.replace(true) {
            return Err("Recorder is finalizing its journals".into());
        }
        let result = self.finalize_capture(capture).await;
        self.capture.set(None);
        self.stopping_capture.set(false);
        self.busy.set(false);
        result
    }

    async fn finalize_capture(&self, capture: Capture) -> Result<(), String> {
        let doc = self.document.borrow().clone().ok_or("Project is closed")?;
        let current = self.state.get_untracked().ok_or("Project is closed")?;
        let with_midi = !self.midi_capture.get_untracked().is_empty();
        let drained = self.drain_midi_group(&current).await;
        let stop = self.audio.transport("stop").await;
        let closed = match capture.audio_path {
            Some(path) => match self.audio.request(ControlCommand::StopRecording).await {
                Ok(ControlResult::RecordingStopped { recording }) if recording.frame_count > 0 && std::path::Path::new(&recording.path) == path => Ok(Some(recording)),
                Ok(_) => Err("No complete recording frames were received; the take is available for recovery".to_owned()),
                Err(error) => Err(error),
            },
            None => Ok(None),
        };
        let midi = match drained {
            Ok(takes) => self.place_midi_group(&doc, &current, takes).await,
            Err(error) => Err(error),
        };
        let mut state = match &midi {
            Ok(next) => next.clone(),
            Err(_) => doc.snapshot().await.unwrap_or(current),
        };
        let audio = match closed {
            Ok(Some(recording)) => doc
                .edit(
                    Edit::FinishAudioGroup(capture.audio_ids),
                    &state,
                    self.next_operation(),
                )
                .await
                .map(|next| {
                    state = next;
                    Some(recording)
                }),
            other => other,
        };
        if audio.is_err()
            && let Ok(observed) = doc.snapshot().await
        {
            state = observed;
        }
        state.armed_audio.clear();
        state.armed_midi.clear();
        self.state.set(Some(state.clone()));
        let published = self.deploy(&doc, &state).await;
        let audio = audio?;
        midi?;
        stop?;
        published?;
        if let Some(recording) = audio {
            let message = crate::i18n::formatted(
                "Recorded {frames} frames, {dropped} dropped",
                &[
                    ("frames", recording.frame_count.to_string()),
                    ("dropped", recording.dropout_frames.to_string()),
                ],
            );
            self.status.set(if with_midi {
                format!("{} · {message}", self.status.get_untracked())
            } else {
                message
            });
        }
        Ok(())
    }
}

pub fn panel(session: Rc<Session>, state: &Snapshot) -> impl IntoElement + use<> {
    let route = session.clone();
    let capture = session.capture;
    let stop = session.clone();
    let mut rows = vec![
        dynamic(move || {
            let stop = stop.clone();
            if capture.get().is_some() {
                view().child(action("Stop recording", move || stop.stop_armed()))
            } else {
                let id = route.selected.get();
                let Some(input) = route.state.with(|state| {
                    let state = state.as_ref()?;
                    state
                        .channels
                        .iter()
                        .any(|c| c.id == id && c.kind == "audio")
                        .then(|| state.inputs.get(&id).cloned().unwrap_or_default())
                }) else {
                    return view();
                };
                let has_arms = route.state.with(|s| {
                    s.as_ref().is_some_and(|s| {
                        s.inputs.values().any(|v| v.armed)
                            || s.midi_inputs.values().any(|v| v.armed)
                    })
                });
                let label = if has_arms {
                    crate::i18n::message("Record armed tracks")
                } else if input.application.is_some() {
                    crate::i18n::message("Record application audio")
                } else if input.stereo {
                    crate::i18n::formatted(
                        "Record inputs {first}–{last}",
                        &[
                            ("first", input.first.to_string()),
                            ("last", (input.first + 1).to_string()),
                        ],
                    )
                } else {
                    crate::i18n::formatted(
                        "Record input {first}",
                        &[("first", input.first.to_string())],
                    )
                };
                let recorder = route.clone();
                let mut row = view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(action(label, move || recorder.start_armed()));
                for (label, change) in [
                    (
                        if input.armed {
                            "Disarm audio track"
                        } else {
                            "Arm audio track"
                        },
                        heron_project_document::TrackInput {
                            armed: !input.armed,
                            ..input.clone()
                        },
                    ),
                    (
                        "Previous input",
                        heron_project_document::TrackInput {
                            first: input.first.saturating_sub(1).max(1),
                            ..input.clone()
                        },
                    ),
                    (
                        "Next input",
                        heron_project_document::TrackInput {
                            first: (input.first + 1).min(32 - u16::from(input.stereo)),
                            ..input.clone()
                        },
                    ),
                    (
                        if input.stereo {
                            "Switch to mono"
                        } else {
                            "Switch to stereo"
                        },
                        heron_project_document::TrackInput {
                            first: input.first.min(if input.stereo { 32 } else { 31 }),
                            stereo: !input.stereo,
                            ..input.clone()
                        },
                    ),
                    (
                        if input.monitoring {
                            "Stop input monitoring"
                        } else {
                            "Monitor input"
                        },
                        heron_project_document::TrackInput {
                            monitoring: !input.monitoring,
                            ..input.clone()
                        },
                    ),
                ] {
                    if input.application.is_some()
                        && matches!(label, "Previous input" | "Next input")
                    {
                        continue;
                    }
                    let changed = input != change;
                    let edit = route.clone();
                    let id = id.clone();
                    row = row.child(action(label, move || {
                        if changed {
                            edit.edit(Edit::Input(id.clone(), change.clone()))
                        }
                    }));
                }
                row
            }
        })
        .into_element(),
        application::panel(session.clone(), state).into_element(),
    ];
    for issue in &state.take_issues {
        rows.push(
            text(crate::i18n::formatted(
                "Unreadable take journal · {path}",
                &[("path", issue.directory.display().to_string())],
            ))
            .into_element(),
        );
    }
    for journal in state.takes.iter().filter(|t| !t.placed) {
        let id = journal.take.id.clone();
        let recover = session.clone();
        let discard = session.clone();
        rows.push(
            dynamic(move || {
                let discard = discard.clone();
                let recover = recover.clone();
                let key = id.clone();
                let remove = id.clone();
                capture.get().is_none().then(|| {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(text(
                            crate::i18n::message("Pending take {id}").replace("{id}", &key[..8]),
                        ))
                        .child(action("Recover take", move || {
                            recover.edit(Edit::FinishTake {
                                id: key.clone(),
                                repair: true,
                            })
                        }))
                        .child(action("Discard take", move || {
                            discard.edit(Edit::DiscardTake(remove.clone()))
                        }))
                })
            })
            .into_element(),
        );
    }
    view().gap_2().child(rows)
}
