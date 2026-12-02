use super::{Edit, Session, Snapshot};
use crate::{app::action, arrangement};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_project_document::takes::take_id;
use nsh_core::prelude::*;
use std::rc::Rc;

#[cfg(test)]
mod tests;

impl Session {
    fn start_take(self: &Rc<Self>, channels: u16) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(document) = self.document.borrow().as_ref().cloned() else {
            return;
        };
        let Some(state) = self.state.get_untracked() else {
            return;
        };
        let session = self.clone();
        self.busy.set(true);
        self.tasks.spawn(async move {
            let result = async {
                let frame = session.audio.host.telemetry();
                if frame.sample_rate == 0 {
                    return Err("Start the input device before recording".into());
                }
                let start = i64::try_from(
                    u128::from(frame.position_frames)
                        * u128::from(arrangement::PROJECT_SAMPLE_RATE)
                        / u128::from(frame.sample_rate),
                )
                .map_err(|_| "Recording position is out of range")?;
                let id = session.next_operation();
                let key = take_id(&id);
                let next = document
                    .edit(
                        Edit::ReserveTake {
                            channel: session.selected.get_untracked(),
                            start,
                            rate: frame.sample_rate,
                            channels,
                        },
                        &state,
                        id,
                    )
                    .await?;
                let take = next
                    .takes
                    .iter()
                    .find(|t| t.take.id == key)
                    .ok_or("Recording reservation was lost")?;
                let config = take
                    .recording_config(
                        i64::try_from(frame.position_frames)
                            .map_err(|_| "Invalid recording position")?,
                    )
                    .map_err(|e| e.to_string())?;
                session.state.set(Some(next.clone()));
                if take.path.try_exists().map_err(|e| e.to_string())? {
                    return Err("Recover the existing take before recording".into());
                }
                let mut armed = next.clone();
                armed.armed_audio = Some((take.take.channel.clone(), channels));
                session.deploy(&document, &armed).await?;
                let ControlResult::Accepted = session
                    .audio
                    .request(ControlCommand::StartRecording { config })
                    .await?
                else {
                    return Err("Recorder did not acknowledge the take".into());
                };
                if let Err(err) = session.audio.transport("record").await {
                    let _ = session.audio.request(ControlCommand::StopRecording).await;
                    return Err(err);
                }
                session.capture.set(Some(key));
                session.status.set(crate::i18n::message("Recording input"));
                Ok(())
            }
            .await;
            if let Err(err) = result {
                session.busy.set(false);
                session.status.set(err);
            }
        });
    }

    pub(super) fn stop_take(self: &Rc<Self>) {
        let Some(id) = self.capture.get_untracked() else {
            return;
        };
        if self.stopping_capture.replace(true) {
            return;
        }
        let session = self.clone();
        self.tasks.spawn(async move {
            let result = async {
                let stop = session.audio.transport("stop").await;
                let ControlResult::RecordingStopped { recording } =
                    session.audio.request(ControlCommand::StopRecording).await?
                else {
                    return Err("Recorder did not finalize the take".into());
                };
                let state = session.state.get_untracked().ok_or("Project is closed")?;
                let take = state.takes.iter().find(|t| t.take.id == id)
                    .ok_or("Recording journal is missing")?;
                if take.path != std::path::Path::new(&recording.path) || recording.frame_count <= 0 {
                    return Err("No complete recording frames were received; the take is available for recovery".into());
                }
                let document = session.document.borrow().clone().ok_or("Project is closed")?;
                let next = document.edit(Edit::FinishTake { id, repair: false }, &state, session.next_operation()).await?;
                session.state.set(Some(next.clone()));
                session.deploy(&document, &next).await?;
                stop?;
                Ok(crate::i18n::formatted(
                    "Recorded {frames} frames, {dropped} dropped",
                    &[("frames", recording.frame_count.to_string()), ("dropped", recording.dropout_frames.to_string())],
                ))
            }.await;
            session.capture.set(None);
            session.stopping_capture.set(false);
            session.busy.set(false);
            session
                .status
                .set(result.unwrap_or_else(|error: String| error));
        });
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
                view().child(action("Stop recording", move || stop.stop_take()))
            } else {
                let id = route.selected.get();
                let Some(input) = route.state.with(|state| {
                    let state = state.as_ref()?;
                    state
                        .channels
                        .iter()
                        .any(|c| c.id == id && c.kind == "audio")
                        .then(|| state.inputs.get(&id).copied().unwrap_or_default())
                }) else {
                    return view();
                };
                let label = if input.stereo {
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
                let mut row = view().flex_row().gap_2().child(action(label, move || {
                    recorder.start_take(if input.stereo { 2 } else { 1 })
                }));
                for (label, change) in [
                    (
                        "Previous input",
                        heron_project_document::TrackInput {
                            first: input.first.saturating_sub(1).max(1),
                            ..input
                        },
                    ),
                    (
                        "Next input",
                        heron_project_document::TrackInput {
                            first: (input.first + 1).min(32 - u16::from(input.stereo)),
                            ..input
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
                            ..input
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
                            ..input
                        },
                    ),
                ] {
                    let edit = route.clone();
                    let id = id.clone();
                    row = row.child(action(label, move || {
                        if input != change {
                            edit.edit(Edit::Input(id.clone(), change))
                        }
                    }));
                }
                row
            }
        })
        .into_element(),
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
