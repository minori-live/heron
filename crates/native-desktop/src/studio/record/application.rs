use super::{Edit, Session, Snapshot, action};
use crate::i18n::{formatted, message};
use heron_dsp_runtime::protocol::{
    ApplicationCaptureTargetDescriptor, ControlCommand, ControlResult,
};
use heron_project_document::TrackInput;
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) async fn check_sources(
    s: &Session,
    state: &Snapshot,
    tracks: &[(String, u16)],
) -> Result<(), String> {
    let mut selected = tracks
        .iter()
        .filter_map(|(id, _)| state.inputs.get(id)?.application.as_ref())
        .peekable();
    if selected.peek().is_none() {
        return Ok(());
    }
    if !cfg!(any(windows, target_os = "macos")) {
        return Err(message(
            "Application capture is unavailable on this platform",
        ));
    }
    let ControlResult::ApplicationCaptureTargets { targets } = s
        .audio
        .request(ControlCommand::ListApplicationCaptureTargets)
        .await?
    else {
        return Err(message("Could not list application audio sources"));
    };
    for source in selected {
        if source.platform != std::env::consts::OS {
            return Err(message(
                "Application capture is unavailable on this platform",
            ));
        }
        let mut matching = targets
            .iter()
            .filter(|candidate| source.matches_application(&candidate.logical_target));
        if matching.next().is_none() {
            return Err(format!(
                "{} · {}",
                source.executable_name,
                message("Application is unavailable")
            ));
        }
        if matching.next().is_some() {
            return Err(format!(
                "{} · {}",
                source.executable_name,
                message("Multiple matching applications")
            ));
        }
    }
    Ok(())
}

pub(super) fn panel(s: Rc<Session>, state: &Snapshot) -> impl IntoElement + use<> {
    let selected = s.selected;
    selected_panel(s, state, move || selected.get())
}

pub(in crate::studio) fn selected_panel<F: Fn() -> String + 'static>(
    s: Rc<Session>,
    state: &Snapshot,
    selected: F,
) -> impl IntoElement + use<F> {
    let tracks: Vec<_> = state
        .channels
        .iter()
        .filter(|c| c.kind == "audio")
        .map(|c| {
            (
                c.id.clone(),
                state.inputs.get(&c.id).cloned().unwrap_or_default(),
            )
        })
        .collect();
    let choices = signal(None::<(String, Vec<ApplicationCaptureTargetDescriptor>)>);
    dynamic(move || {
        let id = selected();
        let (_, input) = tracks.iter().find(|(track, _)| *track == id)?;
        let mut controls = view().gap_1();
        let active = s.capture.get().is_some();
        if !cfg!(any(windows, target_os = "macos")) {
            controls = controls.child(text(message(
                "Application capture is unavailable on this platform",
            )));
        } else if !active {
            let browse = s.clone();
            let track = id.clone();
            controls = controls.child(action("Choose application audio", move || {
                if choices.with(|v| v.as_ref().is_some_and(|(id, _)| *id == track)) {
                    choices.set(None);
                    return;
                }
                let s = browse.clone();
                let track = track.clone();
                s.tasks.spawn(async move {
                    match s
                        .audio
                        .request(ControlCommand::ListApplicationCaptureTargets)
                        .await
                    {
                        Ok(ControlResult::ApplicationCaptureTargets { targets }) => {
                            choices.set(Some((track, targets)))
                        }
                        Ok(_) => s
                            .status
                            .set(message("Could not list application audio sources")),
                        Err(e) => s.status.set(e),
                    }
                });
            }));
        }
        if let Some(target) = &input.application {
            let target = target.clone();
            let status = s.clone();
            let mut row = view()
                .flex_row()
                .gap_2()
                .child(text(formatted(
                    "Application input · {name}",
                    &[("name", target.executable_name.clone())],
                )))
                .child(action("Check capture status", move || {
                    let s = status.clone();
                    let target = target.clone();
                    s.tasks.spawn(async move {
                        match s
                            .audio
                            .request(ControlCommand::ApplicationCaptureSnapshot)
                            .await
                        {
                            Ok(ControlResult::ApplicationCaptures { captures }) => {
                                let status = captures
                                    .iter()
                                    .rev()
                                    .find(|c| target.matches_application(&c.logical_target))
                                    .map_or_else(
                                        || message("Inactive"),
                                        |c| {
                                            formatted(
                                                "Capture {status} · {frames} dropped frames",
                                                &[
                                                    ("status", status_text(&c.status)),
                                                    ("frames", c.dropout_frames.to_string()),
                                                ],
                                            )
                                        },
                                    );
                                s.status.set(status);
                            }
                            Ok(_) => s.status.set(message("Could not read capture status")),
                            Err(e) => s.status.set(e),
                        }
                    });
                }));
            if !active {
                let edit = s.clone();
                let track = id.clone();
                let hardware = TrackInput {
                    application: None,
                    ..input.clone()
                };
                row = row.child(action("Use hardware input", move || {
                    choices.set(None);
                    edit.edit(Edit::Input(track.clone(), hardware.clone()));
                }));
            }
            controls = controls.child(row);
        }
        if let Some((track, targets)) = choices.get()
            && track == id
            && !active
        {
            if targets.is_empty() {
                controls = controls.child(text(message("No application audio sources found")));
            }
            for candidate in targets {
                let edit = s.clone();
                let id = id.clone();
                let updated = TrackInput {
                    application: Some(candidate.logical_target),
                    ..input.clone()
                };
                let label = format!("{} · {}", candidate.display_name, candidate.executable_path);
                controls = controls.child(action(label, move || {
                    choices.set(None);
                    edit.edit(Edit::Input(id.clone(), updated.clone()));
                }));
            }
        }
        Some(controls)
    })
}

fn status_text(status: &str) -> String {
    match status {
        "inactive" => message("Inactive"),
        "capturing" => message("Capturing"),
        "no-stream" => message("No audio stream"),
        "target-missing" => message("Application is unavailable"),
        "ambiguous-target" => message("Multiple matching applications"),
        "target-exited" => message("Application exited"),
        "unsupported" => message("Application capture is unavailable on this platform"),
        "permission-denied" => message("Capture permission denied"),
        _ => status.to_owned(),
    }
}
