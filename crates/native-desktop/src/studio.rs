mod bounce;
mod mixer;
mod musical;
mod piano_roll;
mod plugins;
mod record;
mod sends;
mod timeline;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_project_document::OpenMode;
use nsh_core::{
    file_dialog::{FileFilter, OpenDialog, SaveDialog},
    prelude::*,
};

use crate::{
    app::action,
    arrangement,
    audio::AudioSession,
    document::{Document, Edit, OpenError, Snapshot},
};

type AssetWaveform = (String, Vec<(f32, f32)>);
pub struct Session {
    pub(super) meters: Signal<Vec<heron_audio_host::runtime::embedded::EmbeddedMeter>>,
    audio: Arc<AudioSession>,
    rack: plugins::Rack,
    editor: Rc<crate::editor::Editor>,
    deployed: Cell<bool>,
    selected: Signal<String>,
    waveform: Signal<Option<AssetWaveform>>,
    capture: Signal<Option<String>>,
    stopping_capture: Cell<bool>,
    document: RefCell<Option<Document>>,
    operation: Cell<u64>,
    epoch: u64,
    state: Signal<Option<Snapshot>>,
    busy: Signal<bool>,
    status: Signal<String>,
    recover: Signal<Option<PathBuf>>,
}

impl Session {
    async fn capture_plugins(
        &self,
        doc: &Document,
        mut state: Snapshot,
    ) -> Result<Snapshot, String> {
        let result = self
            .rack
            .capture(&self.audio, doc, &mut state, self.next_operation())
            .await;
        self.state.set(Some(state.clone()));
        result.map(|()| state)
    }

    pub async fn dirty(&self) -> Result<bool, String> {
        if self.busy.get_untracked() {
            return Err("Wait for the current document operation".into());
        }
        let document = self.document.borrow().clone();
        let (Some(doc), Some(state)) = (document, self.state.get_untracked()) else {
            return Ok(false);
        };
        self.busy.set(true);
        let result = self.capture_plugins(&doc, state).await.map(|s| s.dirty);
        self.busy.set(false);
        result
    }

    async fn deploy(&self, doc: &Document, state: &Snapshot) -> Result<(), String> {
        if let Some(handle) = self.editor.project_instance()
            && !self
                .rack
                .keeps(&handle, state, self.audio.host.telemetry().sample_rate)
        {
            self.editor.release().await?;
        }
        self.rack
            .deploy(&self.audio, doc, state, self.next_operation())
            .await?;
        self.deployed.set(true);
        Ok(())
    }

    pub fn open_initial(self: &Rc<Self>, path: PathBuf) {
        self.busy.set(true);
        let session = self.clone();
        spawn(async move {
            session.load(path, Some(OpenMode::Ask)).await;
            session.busy.set(false);
        });
    }

    pub async fn release(&self, choice: crate::app::CloseChoice) -> Result<(), String> {
        if self.busy.get_untracked() {
            return Err("Wait for the current document operation".into());
        }
        self.busy.set(true);
        let result = async {
            let document = self.document.borrow().as_ref().cloned();
            if let (Some(state), Some(doc)) = (self.state.get_untracked(), document.as_ref()) {
                if choice != crate::app::CloseChoice::Discard {
                    let captured = self.capture_plugins(doc, state.clone()).await?;
                    if choice == crate::app::CloseChoice::Save {
                        let saved = doc
                            .edit(Edit::Save, &captured, self.next_operation())
                            .await?;
                        self.state.set(Some(saved));
                    }
                }
                self.rack
                    .release(&self.audio, &state, self.next_operation())
                    .await?;
            }
            self.audio.request(ControlCommand::StopAudioEngine).await?;
            if let Some(doc) = document {
                doc.close(choice == crate::app::CloseChoice::Discard)
                    .await?;
            }
            self.document.replace(None);
            self.state.set(None);
            self.waveform.set(None);
            self.recover.set(None);
            self.deployed.set(false);
            self.selected.set("audio-1".into());
            Ok(())
        }
        .await;
        self.busy.set(false);
        result
    }

    pub fn new(
        audio: Arc<AudioSession>,
        editor: Rc<crate::editor::Editor>,
        status: Signal<String>,
    ) -> Rc<Self> {
        Rc::new(Self {
            meters: signal(Vec::new()),
            rack: plugins::Rack::default(),
            editor,
            document: RefCell::default(),
            epoch: audio.host.session_epoch(),
            audio,
            operation: Cell::new(1),
            state: signal(None),
            busy: signal(false),
            status,
            recover: signal(None),
            selected: signal("audio-1".into()),
            deployed: Cell::new(false),
            waveform: signal(None),
            capture: signal(None),
            stopping_capture: Cell::new(false),
        })
    }

    fn next_operation(&self) -> String {
        let index = self.operation.get();
        self.operation.set(index + 1);
        format!("native-{}-{index}", self.epoch)
    }

    pub fn play(self: &Rc<Self>) {
        if self.busy.get_untracked() {
            return;
        }
        let session = self.clone();
        self.busy.set(true);
        spawn(async move {
            let result = async {
                if let Some(state) = session.state.get_untracked() {
                    let doc = session
                        .document
                        .borrow()
                        .clone()
                        .ok_or("Open a Studio document")?;
                    session.deploy(&doc, &state).await?;
                }
                session.audio.transport("play").await
            }
            .await;
            session.status.set(result.unwrap_or_else(|error| error));
            session.busy.set(false);
        });
    }

    fn file_edit(self: &Rc<Self>, copy: bool) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let session = self.clone();
        spawn(async move {
            let result = if copy {
                pick_save_path(
                    SaveDialog::new()
                        .title("Save a project copy")
                        .filter(FileFilter::new("Heron Studio", ["hrs", "heron"])),
                )
                .await
            } else {
                pick_paths(
                    OpenDialog::files()
                        .title("Import audio")
                        .filter(FileFilter::new(
                            "Audio",
                            [
                                "wav", "bwf", "rf64", "flac", "mp3", "ogg", "m4a", "aiff", "aif",
                                "aac",
                            ],
                        )),
                )
                .await
                .map(|v| v.and_then(|paths| paths.into_iter().next()))
            };
            session.busy.set(false);
            match result {
                Ok(Some(path)) => session.edit(if copy {
                    Edit::SaveCopy(path)
                } else {
                    Edit::Import(path)
                }),
                Ok(None) => {}
                Err(error) => session.status.set(error),
            }
        });
    }

    fn waveform(self: &Rc<Self>, file: PathBuf, asset: heron_project_document::Asset) {
        if self.busy.get_untracked() {
            return;
        }
        let session = self.clone();
        self.busy.set(true);
        spawn(async move {
            let id = asset.id.clone();
            match blocking(move || crate::wave::peaks(&file, &arrangement::media_range(&asset)))
                .await
            {
                Ok(Ok(values)) => session.waveform.set(Some((id, values))),
                Ok(Err(error)) => session.status.set(error.to_string()),
                Err(error) => session.status.set(error.to_string()),
            }
            session.busy.set(false);
        });
    }
    fn pick(self: &Rc<Self>, create: bool) {
        if self.busy.get_untracked() || self.recover.get_untracked().is_some() {
            return;
        }
        if self.state.get_untracked().is_some_and(|s| s.dirty) {
            self.status
                .set("Save the open project before switching projects".into());
            return;
        }
        let session = self.clone();
        self.busy.set(true);
        spawn(async move {
            let filter = FileFilter::new("Heron Studio", ["hrs", "heron"]);
            let result = if create {
                pick_save_path(
                    SaveDialog::new()
                        .title("New Studio project")
                        .file_name("Untitled.hrs")
                        .filter(filter),
                )
                .await
            } else {
                pick_paths(
                    OpenDialog::files()
                        .title("Open Studio project")
                        .filter(filter),
                )
                .await
                .map(|paths| paths.and_then(|v| v.into_iter().next()))
            };
            match result {
                Ok(Some(path)) => {
                    session
                        .load(path, if create { None } else { Some(OpenMode::Ask) })
                        .await
                }
                Ok(None) => {}
                Err(error) => session.status.set(error),
            }
            session.busy.set(false);
        });
    }

    async fn load(&self, path: PathBuf, mode: Option<OpenMode>) {
        let Some(dir) = data_dir() else {
            self.status
                .set("Heron has no application data directory".into());
            return;
        };
        if self
            .state
            .get_untracked()
            .is_some_and(|existing| existing.path == path)
        {
            self.status.set("This project is already open".into());
            return;
        }
        let previous = self.document.borrow().clone();
        if let (Some(doc), Some(state)) = (previous.as_ref(), self.state.get_untracked()) {
            match self.capture_plugins(doc, state).await {
                Ok(state) if state.dirty => {
                    self.status
                        .set("Save the open project before switching projects".into());
                    return;
                }
                Err(error) => {
                    self.status.set(error);
                    return;
                }
                Ok(_) => {}
            }
        }
        match Document::open(path.clone(), dir.join("studio-recovery"), mode).await {
            Ok((document, state)) => {
                let switch = async {
                    if self.deployed.get() {
                        self.audio.transport("stop").await?;
                    }
                    if let (Some(doc), Some(old)) = (previous, self.state.get_untracked()) {
                        self.editor.release().await?;
                        self.rack
                            .release(&self.audio, &old, self.next_operation())
                            .await?;
                        doc.close(false).await?;
                    }
                    Ok::<(), String>(())
                }
                .await;
                if let Err(error) = switch {
                    self.status.set(error);
                    return;
                }
                self.deployed.set(false);
                self.selected.set("audio-1".into());
                self.waveform.set(None);
                self.document.replace(Some(document));
                self.state.set(Some(state));
                self.recover.set(None);
                self.status.set(String::new());
            }
            Err(OpenError::Recovery) => {
                self.recover.set(Some(path));
            }
            Err(OpenError::Failed(err)) => self.status.set(err),
        }
    }

    fn choose_recovery(self: &Rc<Self>, mode: OpenMode) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(path) = self.recover.get_untracked() else {
            return;
        };
        let session = self.clone();
        self.busy.set(true);
        spawn(async move {
            session.load(path, Some(mode)).await;
            session.busy.set(false);
        });
    }

    fn edit(self: &Rc<Self>, command: Edit) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(state) = self.state.get_untracked() else {
            return;
        };
        let Some(document) = self.document.borrow().as_ref().cloned() else {
            return;
        };
        self.busy.set(true);
        let id = self.next_operation();
        let graph_changed = !matches!(&command, Edit::Save | Edit::SaveCopy(_) | Edit::Import(_));
        let session = self.clone();
        spawn(async move {
            let edit = async {
                let current = if matches!(
                    &command,
                    Edit::Save
                        | Edit::SaveCopy(_)
                        | Edit::Undo
                        | Edit::Redo
                        | Edit::Plugin(heron_project_document::studio_plugins::PluginEdit::Remove(
                            _
                        ))
                ) {
                    session.capture_plugins(&document, state).await?
                } else {
                    state
                };
                document.edit(command, &current, id).await
            }
            .await;
            match edit {
                Ok(updated) => {
                    session.state.set(Some(updated.clone()));
                    let result = if graph_changed && session.deployed.get() {
                        session.deploy(&document, &updated).await
                    } else if graph_changed {
                        session
                            .rack
                            .prune_editors(&session.audio, &updated, &session.editor)
                            .await
                    } else {
                        Ok(())
                    };
                    session.status.set(result.err().unwrap_or_default());
                }
                Err(error) => session.status.set(error),
            }
            session.busy.set(false);
        });
    }
}

pub fn panel(session: Rc<Session>) -> impl IntoElement {
    let audio = Arc::clone(&session.audio);
    let status = session.status;
    let piano = session.clone();
    let new = session.clone();
    let open = session.clone();
    let recovery = session.clone();
    view()
        .gap_2()
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text("Studio").text_lg())
                .child(action("New project", move || new.pick(true)))
                .child(action("Open project", move || open.pick(false))),
        )
        .child(timeline::panel(session.clone()))
        .child(piano_roll::view(piano))
        .child(dynamic(move || {
            recovery.recover.get().map(|_| {
                let recover = recovery.clone();
                let saved = recovery.clone();
                let cancel = recovery.clone();
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(text("Unsaved edits were found"))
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
                let add = session.clone();
                let save = session.clone();
                let undo = session.clone();
                let redo = session.clone();
                let copy = session.clone();
                let import = session.clone();
                let title = state.path.file_name().unwrap_or_default().to_string_lossy();
                let dirty = if state.dirty { " · unsaved" } else { "" };
                let file = state.path.clone();
                view()
                    .gap_2()
                    .child(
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
                    .child(mixer::add_controls(add))
                    .child(plugins::panel(session.clone(), &state))
                    .child(bounce::panel(session.clone()))
                    .child(record::panel(session.clone(), &state))
                    .child(musical::panel(session.clone(), &state))
                    .child(
                        state
                            .channels
                            .into_iter()
                            .map(|channel| mixer::strip(channel, session.clone()))
                            .collect::<Vec<_>>(),
                    )
                    .child(
                        state
                            .assets
                            .into_iter()
                            .map(|asset| {
                                let audio = Arc::clone(&audio);
                                let path = file.clone();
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
                                                let position = place.audio.host.telemetry();
                                                let rate = position.sample_rate.max(1);
                                                let frames = u128::from(position.position_frames)
                                                    * u128::from(arrangement::PROJECT_SAMPLE_RATE)
                                                    / u128::from(rate);
                                                if let Ok(start_frame) = i64::try_from(frames) {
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
                                                let media_range =
                                                    Some(arrangement::media_range(&asset));
                                                spawn(async move {
                                                    match audio
                                                        .request(
                                                            ControlCommand::StartAssetAudition {
                                                                path,
                                                                media_range,
                                                                hardware_outputs: [1, 2],
                                                            },
                                                        )
                                                        .await
                                                    {
                                                        Ok(ControlResult::Accepted) => {
                                                            status.set(String::new())
                                                        }
                                                        Err(error) => status.set(error),
                                                        _ => status.set(
                                                            "Unexpected audition response".into(),
                                                        ),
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
            })
        }))
}
