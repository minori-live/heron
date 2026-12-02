mod bounce;
mod freeze;
pub(crate) mod midi_control;
mod midi_record;
mod mixer;
mod musical;
mod piano_roll;
mod plugins;
mod record;
mod sends;
mod timeline;
mod workspace;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};
pub(crate) use workspace::{Tab, navigation, panel};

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
    pub(super) tasks: crate::tasks::WindowTasks,
    pub(super) meters: Signal<Vec<heron_audio_host::runtime::embedded::EmbeddedMeter>>,
    pub(crate) recovered_device: Signal<Option<heron_dsp_runtime::protocol::AudioEngineConfig>>,
    audio: Arc<AudioSession>,
    rack: plugins::Rack,
    unavailable_plugins: Signal<std::collections::BTreeMap<String, String>>,
    editor: Rc<crate::editor::Editor>,
    deployed: Cell<bool>,
    pending_seek: Cell<Option<i64>>,
    selected: Signal<String>,
    selected_region: Signal<String>,
    waveform: Signal<Option<AssetWaveform>>,
    bouncing: Signal<bool>,
    cancel_bounce: Signal<bool>,
    wave_cancel: RefCell<Option<Arc<std::sync::atomic::AtomicBool>>>,
    capture: Signal<Option<record::Capture>>,
    midi_capture: Signal<Vec<String>>,
    importing: Signal<bool>,
    import_control: RefCell<Option<Arc<heron_project_document::audio_import::ImportControl>>>,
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
    pub fn update_idle(&self) -> bool {
        !self.busy.get_untracked()
            && self.capture.get_untracked().is_none()
            && self.audio.host.pending_requests() == 0
            && self.audio.host.telemetry().transport_state == 0
    }
    pub fn has_document(&self) -> bool {
        self.document.borrow().is_some()
    }
    pub(crate) fn project_path(&self) -> Option<PathBuf> {
        self.state
            .with_untracked(|state| state.as_ref().map(|s| s.path.clone()))
    }
    pub(crate) fn capture_finalizing(&self) -> bool {
        self.stopping_capture.get()
    }
    pub(crate) async fn restore_device_graph(&self) -> Result<(), String> {
        let document = self.document.borrow().clone();
        if let (Some(doc), Some(snapshot)) = (document, self.state.get_untracked()) {
            self.deploy(&doc, &snapshot).await?;
        }
        Ok(())
    }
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
        self.finish_capture().await?;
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
        let mut unavailable = self
            .rack
            .deploy(&self.audio, doc, state, self.next_operation())
            .await?;
        // Disabled and frozen slots are absent from the playback graph.
        // Keep their diagnostic until the processor can actually be loaded.
        self.unavailable_plugins.with_untracked(|previous| {
            for (id, reason) in previous {
                if state.plugins.iter().any(|p| &p.slot.id == id)
                    && self.rack.active_handle(id).is_none()
                {
                    unavailable
                        .entry(id.clone())
                        .or_insert_with(|| reason.clone());
                }
            }
        });
        self.unavailable_plugins.set(unavailable);
        self.deployed.set(true);
        Ok(())
    }

    pub(crate) fn current_path(&self) -> Option<PathBuf> {
        self.state.with(|s| s.as_ref().map(|s| s.path.clone()))
    }
    pub fn open_initial(self: &Rc<Self>, path: PathBuf, create: bool) {
        self.busy.set(true);
        let session = self.clone();
        self.tasks.spawn(async move {
            session.load(path, (!create).then_some(OpenMode::Ask)).await;
            session.busy.set(false);
        });
    }

    pub async fn release(&self, choice: crate::app::CloseChoice) -> Result<(), String> {
        self.finish_capture().await?;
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
            self.clear_waveform();
            self.recover.set(None);
            self.deployed.set(false);
            self.pending_seek.set(None);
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
            tasks: crate::tasks::WindowTasks::here(),
            meters: signal(Vec::new()),
            recovered_device: signal(None),
            rack: plugins::Rack::default(),
            unavailable_plugins: signal(Default::default()),
            editor,
            document: RefCell::default(),
            epoch: audio.host.session_epoch(),
            audio,
            operation: Cell::new(1),
            state: signal(None),
            busy: signal(false),
            importing: signal(false),
            import_control: RefCell::default(),
            status,
            recover: signal(None),
            selected: signal("audio-1".into()),
            selected_region: signal(String::new()),
            deployed: Cell::new(false),
            pending_seek: Cell::new(None),
            waveform: signal(None),
            bouncing: signal(false),
            cancel_bounce: signal(false),
            wave_cancel: RefCell::default(),
            capture: signal(None),
            midi_capture: signal(Vec::new()),
            stopping_capture: Cell::new(false),
        })
    }

    fn next_operation(&self) -> String {
        let index = self.operation.get();
        self.operation.set(index + 1);
        format!("native-{}-{index}", self.epoch)
    }
    pub(crate) fn perform_command(self: &Rc<Self>, id: &str) {
        match id {
            "edit.split-at-playhead" => {
                let id = self.selected_region.get_untracked();
                if let Some(frame) = timeline::playhead(self)
                    && !id.is_empty()
                {
                    self.edit(Edit::SplitRegion(id, frame));
                } else {
                    self.status.set(crate::i18n::message(
                        "Select an audio region and place the playhead inside it",
                    ));
                }
            }
            "transport.toggle-playback" if self.audio.host.telemetry().transport_state == 0 => {
                self.play()
            }
            "transport.toggle-playback" => self.stop_transport(),
            "recording.toggle" if self.capture.get_untracked().is_some() => self.stop_armed(),
            "recording.toggle" => self.start_armed(),
            "transport.toggle-loop" | "transport.go-to-start" => {
                if self.busy.get_untracked() {
                    return;
                }
                let s = self.clone();
                let cycle = id == "transport.toggle-loop";
                self.tasks.spawn(async move {
                    use heron_dsp_runtime::protocol::{ControlResult, TransportControl};
                    let result = async {
                        if cycle {
                            let ControlResult::TransportSnapshot { transport } =
                                s.audio.request(ControlCommand::TransportSnapshot).await?
                            else {
                                return Err("Missing transport state".to_owned());
                            };
                            let cmd = TransportControl {
                                kind: "set-loop".into(),
                                position_frames: None,
                                loop_enabled: Some(!transport.loop_enabled),
                                loop_start_tick: Some(
                                    transport.loop_start_tick.unwrap_or_default(),
                                ),
                                loop_end_tick: Some(
                                    transport.loop_end_tick.filter(|n| *n > 0).unwrap_or(3840),
                                ),
                            };
                            s.audio
                                .request(ControlCommand::Transport { command: cmd })
                                .await?;
                        } else {
                            s.seek_to(0).await?;
                        }
                        Ok(())
                    }
                    .await;
                    if let Err(e) = result {
                        s.status.set(e);
                    }
                });
            }
            _ => {}
        }
    }

    async fn seek_to(&self, project_frame: i64) -> Result<(), String> {
        self.pending_seek.set(Some(project_frame));
        self.apply_pending_seek().await
    }

    async fn apply_pending_seek(&self) -> Result<(), String> {
        let Some(project_frame) = self.pending_seek.get() else {
            return Ok(());
        };
        let clock = self.audio.host.telemetry();
        if clock.sample_rate == 0 {
            return Ok(());
        }
        let frame = i64::try_from(
            i128::from(project_frame) * i128::from(clock.sample_rate)
                / i128::from(arrangement::PROJECT_SAMPLE_RATE),
        )
        .map_err(|_| "Invalid recording position")?;
        if !self.deployed.get() || clock.graph_revision == 0 {
            let doc = self
                .document
                .borrow()
                .clone()
                .ok_or("Open a Studio document")?;
            let state = self.state.get_untracked().ok_or("Open a Studio document")?;
            self.deploy(&doc, &state).await?;
        }
        self.audio.position_transport("seek", Some(frame)).await?;
        // Transport commands are queued. A stopped mixer parks exactly on the
        // requested frame. During playback it advances beyond it each callback.
        let first = self.audio.host.telemetry().callback_generation;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let ControlResult::TransportSnapshot { transport } = self
                .audio
                .request(ControlCommand::TransportSnapshot)
                .await?
            else {
                return Err("Could not read the transport position".into());
            };
            if self.pending_seek.get() != Some(project_frame) {
                return Ok(());
            }
            if transport.position_frames == frame
                || (transport.state != "stopped"
                    && self.audio.host.telemetry().callback_generation >= first.saturating_add(2))
            {
                self.pending_seek.set(None);
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err("The audio device did not apply the seek".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
    }

    pub fn play(self: &Rc<Self>) {
        if self.busy.get_untracked() {
            return;
        }
        let session = self.clone();
        self.busy.set(true);
        self.tasks.spawn(async move {
            let result = async {
                if let Some(state) = session.state.get_untracked() {
                    let doc = session
                        .document
                        .borrow()
                        .clone()
                        .ok_or("Open a Studio document")?;
                    session.deploy(&doc, &state).await?;
                    session.apply_pending_seek().await?;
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
        self.tasks.spawn(async move {
            let result = if copy {
                pick_save_path(
                    SaveDialog::new()
                        .title(crate::i18n::message("Save a project copy"))
                        .filter(FileFilter::new("Heron Studio", ["hrs", "heron"])),
                )
                .await
            } else {
                pick_paths(
                    OpenDialog::files()
                        .title(crate::i18n::message("Import audio"))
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
                    let control =
                        Arc::new(heron_project_document::audio_import::ImportControl::default());
                    session.import_control.replace(Some(Arc::clone(&control)));
                    session.importing.set(true);
                    Edit::Import(path, control)
                }),
                Ok(None) => {}
                Err(error) => session.status.set(error),
            }
        });
    }

    fn clear_waveform(&self) {
        if let Some(previous) = self.wave_cancel.take() {
            previous.store(true, std::sync::atomic::Ordering::Relaxed)
        }
        self.waveform.set(None);
    }

    fn waveform(self: &Rc<Self>, file: PathBuf, asset: heron_project_document::Asset) {
        self.clear_waveform();
        let session = self.clone();
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.wave_cancel.replace(Some(Arc::clone(&flag)));
        self.tasks.spawn(async move {
            let id = asset.id.clone();
            let read = Arc::clone(&flag);
            let result = blocking(move || {
                crate::wave::peaks(&file, &arrangement::media_range(&asset), &read)
            })
            .await;
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            match result {
                Ok(Ok(values)) => session.waveform.set(Some((id, values))),
                Ok(Err(error)) => session.status.set(error.to_string()),
                Err(error) => session.status.set(error.to_string()),
            }
            session.wave_cancel.take();
        });
    }

    async fn load(&self, path: PathBuf, mode: Option<OpenMode>) {
        let Some(dir) = data_dir() else {
            self.status.set(crate::i18n::message(
                "Heron has no application data directory",
            ));
            return;
        };
        if self
            .state
            .get_untracked()
            .is_some_and(|existing| existing.path == path)
        {
            self.status
                .set(crate::i18n::message("This project is already open"));
            return;
        }
        let previous = self.document.borrow().clone();
        if let (Some(doc), Some(state)) = (previous.as_ref(), self.state.get_untracked()) {
            match self.capture_plugins(doc, state).await {
                Ok(state) if state.dirty => {
                    self.status.set(crate::i18n::message(
                        "Save the open project before switching projects",
                    ));
                    return;
                }
                Err(error) => {
                    self.status.set(error);
                    return;
                }
                Ok(_) => {}
            }
        }
        let root = crate::preferences::get()
            .recovery_root(dir)
            .join("studio-recovery");
        match Document::open(path.clone(), root, mode).await {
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
                self.pending_seek.set(None);
                self.selected.set("audio-1".into());
                self.selected_region.set(String::new());
                self.clear_waveform();
                self.document.replace(Some(document));
                let slots = state.plugins.clone();
                match blocking(move || plugins::missing_sources(&slots)).await {
                    Ok(unavailable) => {
                        self.unavailable_plugins.set(unavailable);
                        self.status.set(String::new());
                    }
                    Err(error) => {
                        self.unavailable_plugins.set(Default::default());
                        self.status.set(error.to_string());
                    }
                }
                self.state.set(Some(state));
                self.recover.set(None);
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
        self.tasks.spawn(async move {
            session.load(path, Some(mode)).await;
            session.busy.set(false);
        });
    }

    pub(crate) fn edit(self: &Rc<Self>, command: Edit) {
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
        let importing = matches!(&command, Edit::Import(..));
        let monitor =
            matches!(&command, Edit::Input(_, _)) && self.audio.host.telemetry().sample_rate != 0;
        let graph_changed = !matches!(&command, Edit::Save | Edit::SaveCopy(_) | Edit::Import(..));
        let session = self.clone();
        self.tasks.spawn(async move {
            let edit = async {
                let current = if matches!(
                    &command,
                    Edit::Save
                        | Edit::SaveCopy(_)
                        | Edit::Undo
                        | Edit::Redo
                        | Edit::Plugin(
                            heron_project_document::studio_plugins::PluginEdit::Audio { .. }
                        )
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
                    let result = if graph_changed && (monitor || session.deployed.get()) {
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
            if importing {
                session.import_control.replace(None);
                session.importing.set(false);
            }
            session.busy.set(false);
        });
    }
}
