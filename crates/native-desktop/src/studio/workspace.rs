use super::{
    Edit, Session, Snapshot, action, arrangement, bounce, freeze, midi_record, mixer, musical,
    piano_roll, plugins, record, timeline,
};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_project_document::OpenMode;
use nsh_base::button;
use nsh_core::prelude::*;
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Arrange,
    Mixer,
    Library,
    Settings,
}

pub(crate) fn navigation(tab: Signal<Tab>, live: Signal<bool>) -> impl IntoElement {
    dynamic(move || {
        let mut row = view().flex_row().gap_1().items_center();
        for (page, label) in [
            (
                Tab::Arrange,
                if live.get() { "Live" } else { "Arrangement" },
            ),
            (Tab::Mixer, "Mixer"),
            (Tab::Library, "Library"),
            (Tab::Settings, "Settings"),
        ] {
            if live.get() && matches!(page, Tab::Mixer | Tab::Library) {
                continue;
            }
            let active = page == tab.get();
            row = row.child(
                button()
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(4.))
                    .bg(rgb(if active { 0x45646c } else { 0x26313a }))
                    .on_press(move || tab.set(page))
                    .child(crate::i18n::caption(label)),
            );
        }
        row
    })
}

pub fn panel(session: Rc<Session>, tab: Signal<Tab>, choose: Rc<dyn Fn(bool)>) -> impl IntoElement {
    let arrange = session.clone();
    let tools = session.clone();
    let channels = session.clone();
    let library = session.clone();
    let new = choose.clone();
    let open = choose;
    let recovery = session.clone();
    let cancel = session.clone();
    let cancel_bounce = session.cancel_bounce;
    let bouncing = session.bouncing;
    view()
        .gap_2()
        .child(dynamic(move || {
            bouncing
                .get()
                .then(|| action("Cancel bounce", move || cancel_bounce.set(true)))
        }))
        .child(dynamic(move || {
            let cancel = cancel.clone();
            cancel.importing.get().then(|| {
                action("Cancel import", move || {
                    if let Some(control) = cancel.import_control.borrow().as_ref()
                        && control.cancel()
                    {
                        cancel.status.set("Cancelling audio import".into());
                    }
                })
            })
        }))
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(crate::i18n::caption("Studio").text_lg())
                .child(action("New project", move || new(true)))
                .child(action("Open project", move || open(false))),
        )
        .child(dynamic(move || {
            recovery.recover.get().map(|_| {
                let recover = recovery.clone();
                let saved = recovery.clone();
                let cancel = recovery.clone();
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(crate::i18n::caption("Unsaved edits were found"))
                    .child(action("Recover edits", move || {
                        recover.choose_recovery(OpenMode::Recover)
                    }))
                    .child(action("Discard edits and open saved", move || {
                        saved.choose_recovery(OpenMode::Saved)
                    }))
                    .child(action("Cancel", move || {
                        if !cancel.busy.get_untracked() {
                            cancel.recover.set(None);
                        }
                    }))
            })
        }))
        .child(dynamic(move || {
            session.state.get().map(|state| {
                let save = session.clone();
                let undo = session.clone();
                let redo = session.clone();
                let copy = session.clone();
                let import = session.clone();
                let title = state.path.file_name().unwrap_or_default().to_string_lossy();
                let dirty = if state.dirty {
                    format!(" · {}", crate::i18n::message("unsaved"))
                } else {
                    String::new()
                };
                view().gap_2().child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(text(format!("{title}{dirty}")).flex_1())
                        .child(action("Undo", move || undo.edit(Edit::Undo)))
                        .child(action("Redo", move || redo.edit(Edit::Redo)))
                        .child(action("Import audio", move || import.file_edit(false)))
                        .child(action("Save a copy", move || copy.file_edit(true)))
                        .child(action("Save", move || save.edit(Edit::Save))),
                )
            })
        }))
        .child(when(
            move || tab.get() == Tab::Arrange,
            move || {
                let tools = tools.clone();
                view()
                    .gap_2()
                    .child(timeline::panel(arrange.clone()))
                    .child(piano_roll::view(arrange.clone()))
                    .child(dynamic(move || {
                        let state = tools.state.get()?;
                        Some(
                            view()
                                .gap_2()
                                .child(record::panel(tools.clone(), &state))
                                .child(midi_record::panel(tools.clone(), &state))
                                .child(musical::panel(tools.clone(), &state))
                                .child(freeze::panel(tools.clone()))
                                .child(bounce::panel(tools.clone())),
                        )
                    }))
            },
        ))
        .child(dynamic(move || {
            if tab.get() != Tab::Mixer {
                return None;
            }
            let state = channels.state.get()?;
            Some(
                view()
                    .gap_2()
                    .child(mixer::add_controls(channels.clone()))
                    .child(plugins::panel(channels.clone(), &state))
                    .child(
                        state
                            .channels
                            .into_iter()
                            .map(|ch| mixer::strip(ch, channels.clone()))
                            .collect::<Vec<_>>(),
                    ),
            )
        }))
        .child(dynamic(move || {
            if tab.get() != Tab::Library {
                return None;
            }
            let state = library.state.get()?;
            Some(assets(library.clone(), state))
        }))
}

fn assets(session: Rc<Session>, state: Snapshot) -> impl IntoElement {
    let status = session.status;
    view().gap_2().child(
        state
            .assets
            .into_iter()
            .map(|asset| {
                let audio = Arc::clone(&session.audio);
                let tasks = session.tasks;
                let path = state.path.clone();
                let place = session.clone();
                let asset_id = asset.id.clone();
                let wave = session.clone();
                let wave_file = path.clone();
                let wave_asset = asset.clone();
                let selected = asset.id.clone();
                let waveform = session.waveform;
                view()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .child(text(asset.name.clone()))
                            .child(action("Place at playhead", move || {
                                if let Some(start_frame) = timeline::playhead(&place) {
                                    place.edit(Edit::Place {
                                        asset_id: asset_id.clone(),
                                        channel_id: place.selected.get_untracked(),
                                        start_frame,
                                    });
                                }
                            }))
                            .child(action("Waveform", move || {
                                wave.waveform(wave_file.clone(), wave_asset.clone())
                            }))
                            .child(action("Audition", move || {
                                let audio = Arc::clone(&audio);
                                let path = path.to_string_lossy().into_owned();
                                let media_range = Some(arrangement::media_range(&asset));
                                tasks.spawn(async move {
                                    match audio
                                        .request(ControlCommand::StartAssetAudition {
                                            path,
                                            media_range,
                                            hardware_outputs: [1, 2],
                                        })
                                        .await
                                    {
                                        Ok(ControlResult::Accepted) => status.set(String::new()),
                                        Err(error) => status.set(error),
                                        _ => status.set(crate::i18n::message(
                                            "Unexpected audition response",
                                        )),
                                    }
                                });
                            })),
                    )
                    .child(dynamic(move || {
                        waveform
                            .get()
                            .filter(|(id, _)| *id == selected)
                            .map(|(_, peaks)| crate::wave::draw(peaks))
                    }))
            })
            .collect::<Vec<_>>(),
    )
}
