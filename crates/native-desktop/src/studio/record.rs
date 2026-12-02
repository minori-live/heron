use super::{Edit, Session, Snapshot};
use crate::{app::action, arrangement};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_project_document::takes::take_id;
use nsh_core::prelude::*;
use std::rc::Rc;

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
        spawn(async move {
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
                session.deploy(&document, &next).await?;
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
                session.status.set("Recording input".into());
                Ok(())
            }
            .await;
            if let Err(err) = result {
                session.busy.set(false);
                session.status.set(err);
            }
        });
    }

    fn stop_take(self: &Rc<Self>) {
        let Some(id) = self.capture.get_untracked() else {
            return;
        };
        if self.stopping_capture.replace(true) {
            return;
        }
        let session = self.clone();
        spawn(async move {
            let result=async{
                let stop=session.audio.transport("stop").await;
                let ControlResult::RecordingStopped{recording}=session.audio.request(ControlCommand::StopRecording).await? else{return Err("Recorder did not finalize the take".into())};
                let state=session.state.get_untracked().ok_or("Project is closed")?;
                let take=state.takes.iter().find(|t|t.take.id==id).ok_or("Recording journal is missing")?;
                if take.path!=std::path::Path::new(&recording.path) || recording.frame_count<=0{return Err("No complete recording frames were received; the take is available for recovery".into())}
                let document=session.document.borrow().as_ref().cloned().ok_or("Project is closed")?;
                let next=document.edit(Edit::FinishTake{id,repair:false},&state,session.next_operation()).await?;
                session.state.set(Some(next));
                stop?;
                Ok(format!("Recorded {} frames, {} dropped",recording.frame_count,recording.dropout_frames))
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
    let mono = session.clone();
    let stereo = session.clone();
    let capture = session.capture;
    let stop = session.clone();
    let mut rows = vec![
        dynamic(move || {
            let stop = stop.clone();
            let mono = mono.clone();
            let stereo = stereo.clone();
            if capture.get().is_some() {
                view().child(action("Stop recording", move || stop.stop_take()))
            } else {
                view()
                    .flex_row()
                    .gap_2()
                    .child(action("Record input 1", move || mono.start_take(1)))
                    .child(action("Record inputs 1–2", move || stereo.start_take(2)))
            }
        })
        .into_element(),
    ];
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
                        .child(text(format!("Pending take {}", &key[..8])))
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
