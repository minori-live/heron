#[cfg(not(windows))]
mod parent;
#[cfg(windows)]
mod win32;

use std::{
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Arc,
};

use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, PluginAudioMode, PluginEditorContext, PluginEditorPreference,
    PluginFormat, PluginLocator, PluginStateEnvelope,
};
#[cfg(not(windows))]
use nsh_core::{desktop::WindowAttributes, element::desktop};
use nsh_core::{file_dialog::OpenDialog, prelude::*};
use serde::Deserialize;

use crate::{app::action, audio::AudioSession};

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
    #[cfg(windows)]
    parent: std::cell::Cell<Option<usize>>,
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
                    editor.project_owned.set(false);
                    editor.name.set(class.name);
                    editor.choices.set(None);
                    editor.active.set(Some(id));
                }
                Ok(_) => editor
                    .status
                    .set(crate::i18n::message("Unexpected plug-in load response")),
                Err(error) => editor.status.set(error),
            }
            editor.busy.set(false);
        });
    }

    #[cfg(not(windows))]
    async fn attach(&self, id: &str, node: nsh_core::NodeId) -> Result<(), String> {
        let audio = Arc::clone(&self.audio);
        let key = id.to_owned();
        run_on_main_thread(move || {
            let registration = parent::registration(node, key)?;
            // SAFETY: registration is for this mounted NSH editor window on its UI thread.
            // Its close request detaches and unregisters before removing the window.
            unsafe { audio.host.register_editor_host(registration) }.map_err(|err| err.to_string())
        })
        .await
        .map_err(|err| err.to_string())??;
        self.open_native(id).await
    }
    async fn open_native(&self, id: &str) -> Result<(), String> {
        match self
            .audio
            .request(ControlCommand::OpenPluginEditor {
                instance_id: id.to_owned(),
                preference: PluginEditorPreference::default(),
                context: PluginEditorContext {
                    plugin_name: self.name.get_untracked(),
                    ..Default::default()
                },
            })
            .await?
        {
            ControlResult::PluginEditor { open: true, .. } => {
                let audio = Arc::clone(&self.audio);
                let key = id.to_owned();
                let attached = run_on_main_thread(move || {
                    audio
                        .host
                        .editor_host_snapshot(&key)
                        .is_some_and(|s| s.attached)
                })
                .await
                .map_err(|err| err.to_string())?;
                if attached {
                    Ok(())
                } else {
                    Err("The plug-in returned without attaching its editor".into())
                }
            }
            _ => Err("The plug-in could not open its native editor".into()),
        }
    }

    async fn detach(&self, id: String) -> Result<(), String> {
        let probe = Arc::clone(&self.audio);
        let key = id.clone();
        if run_on_main_thread(move || {
            probe
                .host
                .editor_host_snapshot(&key)
                .is_some_and(|s| s.attached)
        })
        .await
        .map_err(|e| e.to_string())?
        {
            self.audio
                .request(ControlCommand::ClosePluginEditor {
                    instance_id: id.clone(),
                })
                .await?;
        }
        let audio = Arc::clone(&self.audio);
        let key = id.clone();
        // Unregistration detaches native VST3 and CLAP surfaces synchronously on the UI thread.
        run_on_main_thread(move || audio.host.unregister_editor_host(&key))
            .await
            .map_err(|err| err.to_string())?;
        if !self.project_owned.get() {
            self.audio
                .request(ControlCommand::UnloadPlugin { instance_id: id })
                .await?;
        }
        #[cfg(windows)]
        if let Some(parent) = self.parent.take() {
            run_on_main_thread(move || win32::destroy(parent))
                .await
                .map_err(|e| e.to_string())?;
        }
        self.active.set(None);
        Ok(())
    }

    fn close(self: &Rc<Self>) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(id) = self.active.get_untracked() else {
            return;
        };
        self.busy.set(true);
        let editor = self.clone();
        self.tasks.spawn(async move {
            if let Err(error) = editor.detach(id).await {
                editor.status.set(error);
            }
            editor.busy.set(false);
        });
    }
}

impl Editor {
    pub fn project_instance(&self) -> Option<String> {
        self.project_owned
            .get()
            .then(|| self.active.get_untracked())
            .flatten()
    }
    pub fn new(audio: Arc<AudioSession>, status: Signal<String>) -> Rc<Self> {
        Rc::new(Self {
            tasks: crate::tasks::WindowTasks::here(),
            #[cfg(windows)]
            parent: std::cell::Cell::default(),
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
            let audio = Arc::clone(&self.audio);
            run_on_main_thread(move || audio.host.focus_editor_host(&id))
                .await
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.release().await?;
        self.project_owned.set(true);
        self.name.set(name);
        self.active.set(Some(id));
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

#[cfg(windows)]
pub(crate) fn editor_window(editor: Rc<Editor>) -> impl IntoElement {
    let active = editor.active;
    when(
        move || active.get().is_some(),
        move || {
            let editor = editor.clone();
            spawn(async move {
                if let Some(id) = editor.active.get_untracked() {
                    win32::present(editor, id).await;
                }
            });
            view()
        },
    )
}

#[cfg(not(windows))]
pub(crate) fn editor_window(editor: Rc<Editor>) -> impl IntoElement {
    let close = editor.clone();
    let active = editor.active;
    let name = editor.name;
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    desktop::window()
        .id("vst3-editor")
        .title(move || name.get())
        .default_size(size(px(720.0), px(520.0)))
        .attributes(attrs)
        .open(move || active.get().is_some())
        .on_close_press(move |_| close.close())
        .content(move || {
            let anchor = element_ref();
            let target = anchor;
            let editor = editor.clone();
            let window = desktop::current_window();
            spawn(async move {
                let Some(id) = editor.active.get_untracked() else {
                    return;
                };
                let node = loop {
                    if let Some(node) = target.node() {
                        break node;
                    }
                    timer(std::time::Duration::from_millis(16)).await;
                };
                editor.busy.set(true);
                if let Err(error) = editor.attach(&id, node).await {
                    editor.status.set(error);
                    if let Err(error) = editor.detach(id).await {
                        editor.status.set(error);
                    }
                    editor.busy.set(false);
                    return;
                }
                editor.busy.set(false);
                editor
                    .status
                    .set(format!("{} editor attached", editor.name.get_untracked()));
                let mut last = None;
                while editor.active.get_untracked().as_deref() == Some(id.as_str()) {
                    timer(std::time::Duration::from_millis(64)).await;
                    let Some(frame) = window.state() else {
                        continue;
                    };
                    let size = frame.content_bounds.size;
                    let dims = (
                        size.width.0.round() as u32,
                        size.height.0.round() as u32,
                        f64::from(frame.scale_factor),
                    );
                    let resize = last != Some(dims) && dims.0 > 0 && dims.1 > 0;
                    last = Some(dims);
                    let audio = Arc::clone(&editor.audio);
                    let key = id.clone();
                    let Ok(requested) = run_on_main_thread(move || {
                        let requested = audio
                            .host
                            .drain_editor_host_events()
                            .into_iter()
                            .rev()
                            .find(|e| e.instance_id == key);
                        if resize && requested.is_none() {
                            let _ = audio
                                .host
                                .resize_editor_host(&key, dims.0, dims.1, 0, dims.2);
                        }
                        requested
                    })
                    .await
                    else {
                        break;
                    };
                    if let Some(event) = requested {
                        let border = frame.bounds.size;
                        window.set_bounds(nsh_core::desktop::WindowFrame {
                            width: Some(px(event.width as f32 + border.width.0 - size.width.0)),
                            height: Some(px(event.height as f32 + border.height.0 - size.height.0)),
                            ..Default::default()
                        });
                    }
                }
            });
            view().flex_1().element_ref(&anchor)
        })
}
