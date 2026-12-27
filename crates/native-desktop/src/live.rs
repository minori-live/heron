//! An NSH Live window owns its document worker, candidate generations and audio leases.
mod capture;
mod controls;
mod editor;
mod hardware;
mod health;
mod hierarchy;
mod labels;
mod midi;
mod mixer;
mod parameters;
mod runtime;
mod slots;
#[cfg(test)]
mod tests;
mod worker;

use crate::{app::action, audio::AudioSession, document::OpenError};
use heron_project_document::{
    OpenMode,
    live::{Field, FieldValue, LiveEdit},
};
use nsh_core::{
    file_dialog::{FileFilter, SaveDialog},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    future::Future,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use worker::{State, Worker};

pub(crate) struct Session {
    tasks: crate::tasks::WindowTasks,
    audio: Arc<AudioSession>,
    editor: Rc<crate::editor::Editor>,
    editing: RefCell<Option<Rc<editor::Lease>>>,
    worker: RefCell<Option<Worker>>,
    path: Signal<Option<PathBuf>>,
    state: Signal<Option<State>>,
    recovery: Signal<Option<PathBuf>>,
    can_leave: Signal<bool>,
    document_open: Signal<bool>,
    busy: Signal<bool>,
    status: Signal<String>,
    active_ids: RefCell<BTreeMap<String, String>>,
    retired: RefCell<BTreeMap<String, String>>,
    owns_device: Cell<bool>,
    mixer_visible: Signal<bool>,
    mixer_scroll: heron_native_ui::strip::ScrollPosition,
    midi_learn: Signal<Option<Field>>,
    midi_ports: Signal<Vec<heron_dsp_runtime::protocol::MidiInputPort>>,
    midi_down: RefCell<std::collections::BTreeSet<String>>,
    parameters: Signal<Option<(String, Vec<heron_dsp_runtime::protocol::PluginParameter>)>>,
    meters: Signal<Vec<heron_audio_host::runtime::embedded::EmbeddedMeter>>,
}

impl Session {
    pub(crate) fn toggle_mixer(&self) {
        self.mixer_visible.update(|v| *v = !*v);
    }
    fn next(&self) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
    fn operation(&self) -> String {
        format!("live-{}-{}", self.audio.host.session_epoch(), self.next())
    }
    fn worker(&self) -> Result<Worker, String> {
        self.worker
            .borrow()
            .as_ref()
            .cloned()
            .ok_or_else(|| "Open a Live document".into())
    }
    fn graph_id(&self) -> Result<String, String> {
        Ok(self
            .path
            .get_untracked()
            .ok_or("Missing Live document path")?
            .to_string_lossy()
            .into_owned())
    }
    fn current(&self) -> Result<State, String> {
        self.state
            .get_untracked()
            .ok_or_else(|| "Open a Live document".into())
    }
    fn guard(&self) {
        self.document_open.set(self.worker.borrow().is_some());
        self.can_leave.set(
            !self.busy.get_untracked()
                && self.midi_learn.get_untracked().is_none()
                && !self.owns_device.get()
                && self.state.get_untracked().is_none_or(|s| !s.running),
        );
    }
    pub(crate) async fn check_recovery_device(
        &self,
        config: &heron_dsp_runtime::protocol::AudioEngineConfig,
    ) -> Result<(), String> {
        if self.owns_device.get() {
            runtime::check_devices(&self.audio, &self.current()?.rig, config).await?;
        }
        Ok(())
    }
    fn run<F: Future<Output = Result<(), String>> + 'static>(
        self: &Rc<Self>,
        task: impl FnOnce(Rc<Self>) -> F + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.guard();
        let s = self.clone();
        self.tasks.spawn(async move {
            let result = task(s.clone()).await;
            if s.worker.borrow().is_some()
                && let Ok(worker) = s.worker()
            {
                match worker.with(|d| d.state()).await {
                    Ok(snap) => {
                        if s.state.get_untracked().as_ref() != Some(&snap) {
                            s.state.set(Some(snap));
                        }
                    }
                    Err(err) => {
                        s.status.set(err);
                        s.busy.set(false);
                        s.guard();
                        return;
                    }
                }
            }
            s.status.set(result.err().unwrap_or_default());
            s.busy.set(false);
            s.guard();
        });
    }
    async fn open(&self, path: PathBuf, mode: Option<OpenMode>) -> Result<(), String> {
        if self.midi_learn.get_untracked().is_some() {
            return Err("Finish or cancel MIDI Learn before opening another show".into());
        }
        if self.owns_device.get()
            || self
                .state
                .get_untracked()
                .is_some_and(|s| s.dirty || s.running)
        {
            return Err(
                "Save or discard edits and exit Perform before opening another show".into(),
            );
        }
        let dir = crate::preferences::options::recovery_root(
            data_dir().ok_or("No application data directory")?,
        )
        .join("live-recovery");
        match Worker::open(path.clone(), dir, mode).await {
            Ok((worker, state)) => {
                self.parameters.set(None);
                self.worker.replace(Some(worker));
                self.path.set(Some(path));
                self.recovery.set(None);
                self.state.set(Some(state));
                Ok(())
            }
            Err(OpenError::Recovery) => {
                self.recovery.set(Some(path));
                Ok(())
            }
            Err(OpenError::Failed(err)) => Err(err),
        }
    }
    fn edit(self: &Rc<Self>, edits: Vec<LiveEdit>) {
        self.run(move |s| async move {
            if s.replaces_editor(&edits) {
                s.finish_editor().await?;
            }
            let rev = s.current()?.rig.revision;
            let op = s.operation();
            s.worker()?.with(move |d| d.edit(rev, &op, &edits)).await
        })
    }
    fn select(self: &Rc<Self>, layer: String) {
        self.run(move |s| async move {
            if s.current()?.running {
                s.activate(layer).await
            } else {
                s.finish_editor().await?;
                s.worker()?
                    .with(move |d| {
                        d.doc()?.activation(&layer)?;
                        d.layer = layer;
                        Ok(())
                    })
                    .await
            }
        });
    }
    fn set(self: &Rc<Self>, field: Field, value: Option<FieldValue>) {
        self.run(move |s| async move {
            if matches!(&field, Field::PluginParameter { id, .. } if s.editing_slot(id)) {
                s.finish_editor().await?;
            }
            let current = s.current()?;
            let worker = s.worker()?;
            if current.running {
                let Some(FieldValue::Scalar(n)) = value else {
                    return Err("An override can be removed in Edit".into());
                };
                let ids = s.active_ids.borrow().clone();
                runtime::preview(&s.audio, &ids, &field, n).await?;
                worker
                    .with(move |d| d.observe(field, FieldValue::Scalar(n)))
                    .await
            } else {
                let layer = if value.is_some() {
                    current
                        .rig
                        .fields
                        .get(&field)
                        .map_or("project", |r| r.owner.as_str())
                        .to_owned()
                } else {
                    current.layer
                };
                let op = s.operation();
                worker
                    .with(move |d| {
                        d.edit(
                            current.rig.revision,
                            &op,
                            &[LiveEdit::SetField {
                                layer,
                                field,
                                value,
                            }],
                        )
                    })
                    .await
            }
        });
    }
    pub(crate) fn save(self: &Rc<Self>) {
        self.run(|s| async move {
            s.capture_edit().await?;
            s.worker()?.with(|d| d.save()).await
        })
    }
    pub(crate) async fn dirty(&self) -> Result<bool, String> {
        if !self.can_leave.get_untracked() {
            return Err(crate::i18n::message("Stop Perform before closing the show"));
        }
        self.busy.set(true);
        self.guard();
        let result = async {
            self.finish_editor().await?;
            self.cleanup().await
        }
        .await;
        self.busy.set(false);
        self.guard();
        result?;
        Ok(self.state.get_untracked().is_some_and(|s| s.dirty))
    }
    pub(crate) fn current_path(&self) -> Option<PathBuf> {
        self.path.get()
    }
    pub(crate) fn open_initial(self: &Rc<Self>, path: PathBuf, create: bool) {
        self.run(move |s| async move { s.open(path, (!create).then_some(OpenMode::Ask)).await });
    }
    pub(crate) async fn release(&self, choice: crate::app::CloseChoice) -> Result<(), String> {
        if !self.can_leave.get_untracked() {
            return Err(crate::i18n::message("Stop Perform before closing the show"));
        }
        let worker = self.worker.borrow().clone();
        if let Some(worker) = worker {
            self.busy.set(true);
            self.guard();
            let closed = async {
                self.finish_editor().await?;
                worker
                    .with(move |d| {
                        match choice {
                            crate::app::CloseChoice::Save => d.save()?,
                            crate::app::CloseChoice::Discard => return d.discard(),
                            crate::app::CloseChoice::Recover => {}
                        }
                        drop(d.document.take());
                        Ok(())
                    })
                    .await
            }
            .await;
            self.busy.set(false);
            self.guard();
            closed?;
        }
        self.worker.take();
        self.state.set(None);
        self.parameters.set(None);
        self.path.set(None);
        self.recovery.set(None);
        self.guard();
        Ok(())
    }
    pub(crate) fn save_copy(self: &Rc<Self>) {
        self.run(|s| async move {
            let dialog = SaveDialog::new()
                .filter(FileFilter::new("Heron Live", ["hrl"]))
                .file_name("Show Copy.hrl")
                .title(crate::i18n::message("Save copy"));
            if let Some(path) = pick_save_path(dialog).await? {
                s.capture_edit().await?;
                s.worker()?.with(move |d| d.save_copy(&path)).await?;
            }
            Ok(())
        })
    }
    pub(crate) fn history(self: &Rc<Self>, redo: bool) {
        self.run(move |s| async move {
            s.finish_editor().await?;
            let rev = s.current()?.rig.revision;
            let op = s.operation();
            s.worker()?.with(move |d| d.history(rev, &op, redo)).await
        })
    }
    async fn cleanup(&self) -> Result<(), String> {
        let mut ids = self.retired.take();
        let answer = runtime::release(&self.audio, &mut ids).await;
        self.retired.replace(ids);
        answer
    }
    fn retire(&self, ids: BTreeMap<String, String>) {
        self.retired
            .borrow_mut()
            .extend(ids.into_values().map(|id| (id.clone(), id)));
    }
    async fn activate(&self, layer: String) -> Result<(), String> {
        self.activate_after(layer, false).await
    }
    async fn activate_after(&self, layer: String, discard: bool) -> Result<(), String> {
        self.finish_editor().await?;
        let state = self.current()?;
        if state.pending > 0 && !discard {
            return Err("Capture or discard volatile changes before switching patches".into());
        }
        if !state
            .layers
            .iter()
            .any(|l| l.id == layer && l.kind != "set")
        {
            return Err("Choose Project or a Patch to perform".into());
        }
        let worker = self.worker()?;
        let target = layer.clone();
        let rig = worker.with(move |d| d.doc()?.activation(&target)).await?;
        // A failed shutdown retains ownership until the user explicitly retries Stop.
        if !state.running && self.owns_device.get() {
            return Err("Stop the previous audio session first".into());
        }
        self.cleanup().await?;
        if self.midi_learn.get_untracked().is_some() {
            return Err("Finish or cancel MIDI Learn before performing".into());
        }
        let rate = if state.running {
            self.audio.host.telemetry().sample_rate
        } else {
            let config = rig
                .config
                .audio
                .clone()
                .ok_or("Select and apply this show's audio devices first")?;
            runtime::check_devices(&self.audio, &rig, &config).await?;
            runtime::stop(&self.audio).await?;
            runtime::silence(&self.audio, &rig, self.graph_id()?, self.operation()).await?;
            let rate = runtime::start(&self.audio, config).await?;
            self.owns_device.set(true);
            rate
        };
        if rate != rig.config.sample_rate {
            if !state.running {
                self.stop(false).await?;
            }
            return Err("The selected device cannot run at this show's sample rate".into());
        }
        let operation = self.operation();
        let mut ids = BTreeMap::new();
        let project = self.graph_id()?;
        if let Err(err) =
            runtime::deploy(&self.audio, &rig, rate, project, operation, &mut ids).await
        {
            self.retire(ids);
            if !state.running {
                self.stop(false).await?;
            } else {
                self.cleanup().await?;
            }
            return Err(err);
        }
        let generation = self.next();
        let rev = rig.revision;
        self.retire(self.active_ids.replace(ids));
        self.parameters.set(None);
        worker
            .with(move |d| {
                if discard {
                    d.stop(true)?;
                }
                d.activated(layer, generation, rev)
            })
            .await?;
        self.midi_down.borrow_mut().clear();
        let _ = self.audio.host.drain_midi_control_events();
        midi::configure(&self.audio, &rig.config.enabled_midi_devices).await?;
        self.cleanup().await
    }
    async fn stop(&self, discard: bool) -> Result<(), String> {
        self.finish_editor().await?;
        let current = self.current()?;
        if current.pending > 0 && !discard {
            return Err("Capture changes first, or choose Stop and discard changes".into());
        }
        if self.owns_device.get() {
            runtime::stop(&self.audio).await?;
            runtime::silence(
                &self.audio,
                &current.rig,
                self.graph_id()?,
                self.operation(),
            )
            .await?;
            midi::configure(&self.audio, &[]).await?;
            self.midi_down.borrow_mut().clear();
            self.retire(self.active_ids.take());
            self.worker()?.with(move |d| d.stop(discard)).await?;
            self.cleanup().await?;
            self.owns_device.set(false);
        }
        Ok(())
    }
    pub(crate) fn recovering(&self) -> bool {
        self.recovery.with(|path| path.is_some())
    }
}

pub(crate) fn session(
    audio: Arc<AudioSession>,
    editor: Rc<crate::editor::Editor>,
    status: Signal<String>,
    can_leave: Signal<bool>,
    document_open: Signal<bool>,
    meters: Signal<Vec<heron_audio_host::runtime::embedded::EmbeddedMeter>>,
) -> Rc<Session> {
    let s = Rc::new(Session {
        tasks: crate::tasks::WindowTasks::here(),
        audio,
        editor,
        editing: RefCell::default(),
        worker: RefCell::default(),
        path: signal(None),
        state: signal(None),
        recovery: signal(None),
        can_leave,
        document_open,
        busy: signal(false),
        status,
        active_ids: RefCell::default(),
        retired: RefCell::default(),
        owns_device: Cell::new(false),
        mixer_visible: signal(true),
        mixer_scroll: Default::default(),
        midi_ports: signal(vec![]),
        midi_learn: signal(None),
        midi_down: RefCell::default(),
        meters,
        parameters: signal(None),
    });
    editor::watch_close(&s);
    s
}

pub fn panel(s: Rc<Session>, choose: Rc<dyn Fn(bool)>) -> impl IntoElement {
    midi::poll(Rc::downgrade(&s));
    let new = choose.clone();
    let open = choose;
    let choice = s.clone();
    let docs = s.clone();
    let layout = controls::Workspace::new(s.mixer_visible);
    view()
        .flex_1()
        .w_full()
        .h_full()
        .child(when(
            move || docs.state.with(|st| st.is_none()),
            move || {
                let new = new.clone();
                let open = open.clone();
                view()
                    .flex_row()
                    .gap_2()
                    .child(action("New Live document", move || new(true)))
                    .child(action("Open Live document", move || open(false)))
            },
        ))
        .child(dynamic(move || {
            choice.recovery.get().map(|path| {
                let a = choice.clone();
                let b = choice.clone();
                let pending = choice.recovery;
                let saved = path.clone();
                crate::app::dialog::recovery(
                    path.clone(),
                    choice.busy,
                    choice.status,
                    move || pending.set(None),
                    move || {
                        let p = path.clone();
                        a.run(move |s| async move { s.open(p, Some(OpenMode::Recover)).await })
                    },
                    move || {
                        let p = saved.clone();
                        b.run(move |s| async move { s.open(p, Some(OpenMode::Saved)).await })
                    },
                )
            })
        }))
        .child(dynamic(move || {
            s.state
                .get()
                .map(|state| controls::document(s.clone(), state, layout))
        }))
}
