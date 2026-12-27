mod parameters;
mod parent;
mod toolbar;
mod window;
use std::{
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Arc,
};
pub(crate) use window::editor_window;

use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, PluginAudioMode, PluginEditorAction, PluginEditorContext,
    PluginEditorMode, PluginEditorPreference, PluginEditorToolbarState, PluginFormat,
    PluginLocator, PluginStateEnvelope,
};
use nsh_core::{element::desktop, file_dialog::OpenDialog, prelude::*};
use serde::Deserialize;

use crate::{app::action, audio::AudioSession, i18n::message};

#[derive(Deserialize)]
struct Probe {
    module: Module,
}
#[derive(Deserialize)]
struct Module {
    #[serde(default)]
    vendor: String,
    classes: Vec<Class>,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Class {
    pub(crate) class_id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) vendor: String,
    pub(crate) categories: Vec<String>,
    #[serde(default)]
    pub(crate) supported_audio_modes: Vec<PluginAudioMode>,
    #[serde(default)]
    pub(crate) buses: Vec<ProbeBus>,
    pub(crate) ara: Option<AraClass>,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProbeBus {
    pub index: u32,
    pub direction: String,
    pub kind: String,
    pub name: String,
    pub channels: u32,
    #[serde(default)]
    pub port_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AraClass {
    pub(crate) factory_class_id: String,
}

pub(crate) fn probe(path: &Path) -> Result<Vec<Class>, String> {
    scan(path, true)
}
pub(crate) fn probe_layouts(path: &Path) -> Result<Vec<Class>, String> {
    scan(path, false)
}
fn scan(path: &Path, soft: bool) -> Result<Vec<Class>, String> {
    let name = match format(path)? {
        PluginFormat::Vst3 => "heron-vst3-probe",
        PluginFormat::Clap => "heron-clap-probe",
    };
    let helper = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    run_probe(path, &helper, soft)
}

#[cfg(test)]
pub(crate) fn probe_with(path: &Path, helper: &Path) -> Result<Vec<Class>, String> {
    run_probe(path, helper, true)
}
fn run_probe(path: &Path, helper: &Path, soft: bool) -> Result<Vec<Class>, String> {
    let mut command = Command::new(helper);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW for the packaged console probe.
    }
    if soft {
        command.arg("--soft");
    }
    let output = command
        .arg("--")
        .arg(path)
        .output()
        .map_err(|error| format!("Could not start {}: {error}", helper.display()))?;
    if !output.status.success() {
        return Err(format!("{} failed ({})", helper.display(), output.status));
    }
    // Native plug-ins sometimes write banners to stdout before the probe's JSON.
    let result = output
        .stdout
        .split(|b| *b == b'\n')
        .rev()
        .find_map(|line| serde_json::from_slice::<Probe>(line).ok())
        .ok_or("Plug-in probe did not return its class inventory")?;
    if result.module.classes.is_empty() {
        return Err("No audio plug-in class in this module".into());
    }
    let Module {
        vendor,
        mut classes,
    } = result.module;
    for class in &mut classes {
        if class.vendor.trim().is_empty() {
            class.vendor.clone_from(&vendor);
        }
    }
    Ok(classes)
}

pub(crate) fn format(path: &Path) -> Result<PluginFormat, String> {
    match path.extension().and_then(|s| s.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("clap") => Ok(PluginFormat::Clap),
        Some(ext) if ext.eq_ignore_ascii_case("vst3") => Ok(PluginFormat::Vst3),
        _ => Err("Choose a .vst3 or .clap plug-in".into()),
    }
}

pub struct Editor {
    tasks: crate::tasks::WindowTasks,
    window: std::cell::RefCell<Option<desktop::WindowRef>>,
    generation: std::cell::Cell<u64>,
    registered: std::cell::Cell<bool>,
    opened: std::cell::Cell<bool>,
    close_requested: std::cell::Cell<bool>,
    toolbar: Signal<Option<PluginEditorToolbarState>>,
    error: Signal<String>,
    refresh: Signal<u64>,
    audio: Arc<AudioSession>,
    active: Signal<Option<String>>,
    project_owned: std::cell::Cell<bool>,
    name: Signal<String>,
    choices: Signal<Option<(PathBuf, Vec<Class>)>>,
    busy: Signal<bool>,
    status: Signal<String>,
}

impl Editor {
    fn pick(self: &Rc<Self>) {
        if self.busy.get_untracked() || self.active.get_untracked().is_some() {
            return;
        }
        self.busy.set(true);
        let editor = self.clone();
        self.tasks.spawn(async move {
            match pick_paths(
                OpenDialog::files_and_folders()
                    .title(crate::i18n::message("Open VST3 or CLAP plug-in")),
            )
            .await
            {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        let candidate = path.clone();
                        match blocking(move || probe(&candidate)).await {
                            Ok(Ok(classes)) => editor.choices.set(Some((path, classes))),
                            Ok(Err(error)) => editor.status.set(error),
                            Err(error) => editor.status.set(error.to_string()),
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => editor.status.set(error),
            }
            editor.busy.set(false);
        });
    }

    fn select(self: &Rc<Self>, path: &Path, class: &Class) {
        if self.busy.get_untracked() || self.active.get_untracked().is_some() {
            return;
        }
        let editor = self.clone();
        let format = match format(path) {
            Ok(format) => format,
            Err(err) => {
                self.busy.set(false);
                self.status.set(err);
                return;
            }
        };
        let path = path.to_string_lossy().into_owned();
        let class = class.clone();
        self.busy.set(true);
        self.tasks.spawn(async move {
            let id = format!("editor-{}", class.class_id);
            let sample_rate = editor.audio.host.telemetry().sample_rate;
            let result = editor
                .audio
                .request(ControlCommand::LoadPlugin {
                    instance_id: id.clone(),
                    locator: PluginLocator {
                        format,
                        artifact_path: path,
                        native_id: class.class_id,
                    },
                    plugin_kind: if class
                        .categories
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case("Instrument"))
                    {
                        "instrument"
                    } else {
                        "effect"
                    }
                    .into(),
                    audio_mode: PluginAudioMode::Stereo,
                    active_aux_inputs: vec![],
                    sample_rate: if sample_rate == 0 {
                        48000.0
                    } else {
                        f64::from(sample_rate)
                    },
                    state: PluginStateEnvelope {
                        version: 1,
                        chunks: vec![],
                    },
                    ara_factory_class_id: class.ara.map(|a| a.factory_class_id),
                })
                .await;
            match result {
                Ok(ControlResult::PluginLoaded { .. }) => {
                    editor.begin(id, class.name, false);
                    editor.choices.set(None);
                }
                Ok(_) => editor
                    .status
                    .set(crate::i18n::message("Unexpected plug-in load response")),
                Err(error) => editor.status.set(error),
            }
            editor.busy.set(false);
        });
    }

    fn begin(&self, id: String, name: String, project_owned: bool) {
        self.project_owned.set(project_owned);
        self.generation.set(self.generation.get().wrapping_add(1));
        self.name.set(name);
        self.toolbar.set(None);
        self.error.set(String::new());
        self.close_requested.set(false);
        self.active.set(Some(id));
    }

    async fn attach(
        &self,
        id: &str,
        node: nsh_core::NodeId,
        frame: parent::Frame,
    ) -> Result<(), String> {
        let audio = Arc::clone(&self.audio);
        let key = id.to_owned();
        run_on_main_thread(move || {
            let registration = parent::registration(node, key, frame)?;
            // SAFETY: this auxiliary window remains mounted until detach has
            // closed and unregistered the host on this same platform thread.
            unsafe { audio.host.register_editor_host(registration) }.map_err(|err| err.to_string())
        })
        .await
        .map_err(|err| err.to_string())??;
        self.registered.set(true);
        let result = self
            .audio
            .request(ControlCommand::OpenPluginEditor {
                instance_id: id.to_owned(),
                preference: PluginEditorPreference::default(),
                context: PluginEditorContext {
                    plugin_name: self.name.get_untracked(),
                    ..Default::default()
                },
            })
            .await?;
        let ControlResult::PluginEditor { open: true, .. } = result else {
            return Err(message("Could not open the plug-in editor"));
        };
        // A parameter-only plug-in has no attached view. It still has a live
        // editor session, toolbar, and an explicit close obligation.
        self.opened.set(true);
        Ok(())
    }

    async fn detach(&self, id: String) -> Result<(), String> {
        if self.opened.get() {
            let result = self
                .audio
                .request(ControlCommand::ClosePluginEditor {
                    instance_id: id.clone(),
                })
                .await?;
            if !matches!(result, ControlResult::Accepted) {
                return Err(message("Could not close the plug-in editor"));
            }
            self.opened.set(false);
        }
        if self.registered.get() {
            let audio = Arc::clone(&self.audio);
            let key = id.clone();
            run_on_main_thread(move || audio.host.unregister_editor_host(&key))
                .await
                .map_err(|err| err.to_string())?;
            self.registered.set(false);
        }
        if !self.project_owned.get() {
            crate::plugin_instance::unload(&self.audio, &id).await?;
        }
        self.window.take();
        self.active.set(None);
        Ok(())
    }

    fn close(self: &Rc<Self>) {
        if self.busy.get_untracked() {
            self.close_requested.set(true);
            return;
        }
        let Some(id) = self.active.get_untracked() else {
            return;
        };
        self.close_requested.set(false);
        self.busy.set(true);
        let editor = self.clone();
        self.tasks.spawn(async move {
            if let Err(error) = editor.detach(id).await {
                editor.error.set(error.clone());
                editor.status.set(error);
            }
            editor.busy.set(false);
        });
    }

    fn apply(self: &Rc<Self>, action: PluginEditorAction) {
        let Some(instance_id) = self.active.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || !self.opened.get() {
            return;
        }
        self.busy.set(true);
        self.error.set(String::new());
        let editor = self.clone();
        self.tasks.spawn(async move {
            let native_request = matches!(
                action,
                PluginEditorAction::Mode {
                    mode: PluginEditorMode::Native
                }
            );
            let changing_state = matches!(
                action,
                PluginEditorAction::Compare { .. }
                    | PluginEditorAction::Paste
                    | PluginEditorAction::Undo
                    | PluginEditorAction::Redo
            );
            let result = editor
                .audio
                .request(ControlCommand::ApplyPluginEditorAction {
                    instance_id,
                    action,
                })
                .await;
            match result {
                Ok(ControlResult::PluginEditorToolbar { state }) => {
                    editor.toolbar.set(Some(state));
                    if changing_state {
                        editor.refresh.update(|v| *v += 1);
                    }
                }
                Err(_) if native_request => editor
                    .error
                    .set(message("Native editor unavailable. Showing parameters.")),
                Err(error) => editor.error.set(error),
                Ok(_) => editor
                    .error
                    .set(message("Could not update the plug-in editor")),
            }
            editor.busy.set(false);
        });
    }
}
impl Editor {
    pub(crate) fn active_instance(&self) -> Option<String> {
        self.active.get()
    }

    pub fn project_instance(&self) -> Option<String> {
        self.project_owned
            .get()
            .then(|| self.active.get_untracked())
            .flatten()
    }
    pub fn new(audio: Arc<AudioSession>, status: Signal<String>) -> Rc<Self> {
        Rc::new(Self {
            tasks: crate::tasks::WindowTasks::here(),
            window: Default::default(),
            generation: Default::default(),
            registered: Default::default(),
            opened: Default::default(),
            close_requested: Default::default(),
            toolbar: signal(None),
            error: signal(String::new()),
            refresh: signal(0),
            audio,
            status,
            active: signal(None),
            project_owned: std::cell::Cell::new(false),
            name: signal(String::new()),
            choices: signal(None),
            busy: signal(false),
        })
    }

    pub async fn open_existing(&self, id: String, name: String) -> Result<(), String> {
        if self.busy.get_untracked() {
            return Err("Wait for the plug-in editor operation".into());
        }
        if self.active.get_untracked().as_ref() == Some(&id) {
            if let Some(window) = self.window.borrow().as_ref() {
                window.show();
                window.focus();
            }
            let audio = Arc::clone(&self.audio);
            run_on_main_thread(move || audio.host.focus_editor_host(&id))
                .await
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.release().await?;
        self.begin(id, name, true);
        Ok(())
    }
    pub async fn release(&self) -> Result<(), String> {
        if self.busy.get_untracked() {
            return Err("Wait for the plug-in editor operation".into());
        }
        if let Some(id) = self.active.get_untracked() {
            self.busy.set(true);
            let result = self.detach(id).await;
            self.busy.set(false);
            result?;
        }
        Ok(())
    }
}

pub fn panel(editor: Rc<Editor>) -> impl IntoElement {
    let pick = editor.clone();
    let choices = editor.clone();
    view()
        .gap_2()
        .child(action("Open plug-in editor", move || pick.pick()))
        .child(dynamic(move || {
            choices.choices.get().map(|(path, classes)| {
                view().flex_row().gap_2().child(
                    classes
                        .into_iter()
                        .map(|class| {
                            let editor = choices.clone();
                            let path = path.clone();
                            action(class.name.clone(), move || editor.select(&path, &class))
                        })
                        .collect::<Vec<_>>(),
                )
            })
        }))
}
