use std::{io, path::PathBuf, sync::Arc};

use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDevice, AudioDeviceList, AudioEngineConfig, ControlCommand, ControlResult,
};
use nsh_core::prelude::*;

use crate::{app::action, audio::AudioSession};

#[derive(Clone, Copy)]
struct Selection {
    tasks: crate::tasks::WindowTasks,
    backends: Signal<Vec<AudioBackend>>,
    devices: Signal<Option<AudioDeviceList>>,
    backend: Signal<String>,
    input: Signal<String>,
    output: Signal<String>,
    buffer: Signal<u32>,
    saved: Signal<Option<AudioEngineConfig>>,
    changing: Signal<bool>,
}

impl Selection {
    fn query(self, session: Arc<AudioSession>, backend: String, status: Signal<String>) {
        self.backend.set(backend.clone());
        self.devices.set(None);
        self.input.set(String::new());
        self.output.set(String::new());
        self.tasks.spawn(async move {
            let reply = session
                .request(ControlCommand::ListAudioDevices {
                    backend: backend.clone(),
                })
                .await;
            if self.backend.get_untracked() != backend {
                return;
            }
            match reply {
                Ok(ControlResult::AudioDevices { devices }) => {
                    let saved = self
                        .saved
                        .get_untracked()
                        .filter(|saved| saved.backend == backend);
                    let input = preferred_device(
                        &devices.inputs,
                        saved.as_ref().map(|c| c.input_device_id.as_str()),
                    );
                    let output = if backend.eq_ignore_ascii_case("asio") {
                        devices
                            .outputs
                            .iter()
                            .find(|out| Some(&out.id) == input.map(|dev| &dev.id))
                    } else {
                        preferred_device(
                            &devices.outputs,
                            saved.as_ref().map(|c| c.output_device_id.as_str()),
                        )
                    };
                    self.input
                        .set(input.map_or_else(String::new, |d| d.id.clone()));
                    self.output
                        .set(output.map_or_else(String::new, |d| d.id.clone()));
                    self.devices.set(Some(devices));
                }
                Err(error) => status.set(error),
                _ => status.set(crate::i18n::message("Could not read the device list")),
            }
        });
    }
}

fn preferred_device<'a>(
    devices: &'a [AudioDevice],
    saved: Option<&str>,
) -> Option<&'a AudioDevice> {
    if let Some(id) = saved {
        return devices.iter().find(|device| device.id == id);
    }
    devices
        .iter()
        .find(|d| d.is_default)
        .or_else(|| devices.first())
}

fn preference_file() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("audio-device.json"))
}

fn read_preference(path: PathBuf) -> Result<Option<AudioEngineConfig>, String> {
    match std::fs::File::open(path) {
        Ok(file) => serde_json::from_reader(file)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(crate::preferences::get().audio.clone())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn write_preference(path: PathBuf, config: AudioEngineConfig) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or("Audio settings directory is unavailable")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    serde_json::to_writer(temp.as_file(), &config).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) async fn save_replacement(config: AudioEngineConfig) -> Result<(), String> {
    if let Some(path) = preference_file() {
        blocking(move || write_preference(path, config))
            .await
            .map_err(|e| e.to_string())??;
    }
    Ok(())
}

pub fn panel(
    session: Arc<AudioSession>,
    studio: std::rc::Rc<crate::studio::Session>,
    status: Signal<String>,
) -> impl IntoElement {
    let selection = Selection {
        tasks: crate::tasks::WindowTasks::here(),
        backends: signal(Vec::new()),
        devices: signal(None),
        backend: signal(String::new()),
        input: signal(String::new()),
        output: signal(String::new()),
        buffer: signal(256),
        saved: signal(None),
        changing: signal(false),
    };
    let init = Arc::clone(&session);
    let replaced = studio.recovered_device;
    let changed = session.clone();
    effect(move || {
        if let Some(config) = replaced.get() {
            replaced.set(None);
            selection.buffer.set(config.buffer_size);
            selection.saved.set(Some(config.clone()));
            selection.query(changed.clone(), config.backend, status);
        }
    });
    selection.tasks.spawn(async move {
        if let Some(path) = preference_file() {
            match blocking(move || read_preference(path)).await {
                Ok(Ok(Some(config))) => {
                    selection.buffer.set(config.buffer_size);
                    selection.saved.set(Some(config));
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => status.set(format!("Could not read audio preferences · {error}")),
                Err(error) => status.set(error.to_string()),
            }
        }
        match init.request(ControlCommand::ListAudioBackends).await {
            Ok(ControlResult::AudioBackends { backends }) => {
                let choices: Vec<_> = backends.into_iter().filter(|b| b.available).collect();
                let saved = selection.saved.get_untracked();
                if let Some(first) = choices
                    .iter()
                    .find(|b| saved.as_ref().is_some_and(|c| c.backend == b.id))
                    .or_else(|| choices.first())
                {
                    selection.query(init, first.id.clone(), status);
                }
                selection.backends.set(choices);
            }
            Err(error) => status.set(error),
            _ => status.set(crate::i18n::message("Could not read the audio backends")),
        }
    });
    let choose = Arc::clone(&session);
    let stop = Arc::clone(&session);
    let inspect = Arc::clone(&session);
    view()
        .gap_2()
        .child(crate::i18n::caption("Audio device").text_lg())
        .child(dynamic(move || {
            let selected = selection.backend.get();
            view().flex_row().gap_2().child(
                selection
                    .backends
                    .get()
                    .into_iter()
                    .map(|b| {
                        let label = if b.id == selected {
                            format!("✓ {}", b.label)
                        } else {
                            b.label
                        };
                        let choose = Arc::clone(&choose);
                        action(label, move || {
                            selection.query(Arc::clone(&choose), b.id.clone(), status)
                        })
                    })
                    .collect::<Vec<_>>(),
            )
        }))
        .child(device_list(selection, true))
        .child(device_list(selection, false))
        .child(dynamic(move ||{
            let current=selection.buffer.get();
            view().flex_row().items_center().gap_2().child(crate::i18n::caption("Buffer (frames)"))
                .child([64,128,256,512,1024].map(|size|{
                    action(if size==current {format!("✓ {size}")}else{size.to_string()},move ||selection.buffer.set(size))
                }).into_iter().collect::<Vec<_>>())
        }))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action("Start audio", move || {
                    if selection.changing.get_untracked(){return;}
                    let session = Arc::clone(&session);
                    let config = AudioEngineConfig {
                        backend: selection.backend.get_untracked(),
                        input_device_id: selection.input.get_untracked(),
                        output_device_id: selection.output.get_untracked(),
                        buffer_size: selection.buffer.get_untracked(),
                        session_sample_rate: None,
                    };
                    if config.input_device_id.is_empty() || config.output_device_id.is_empty() {
                        status.set(crate::i18n::message("Choose an input and an output device"));
                        return;
                    }
                    selection.changing.set(true);
                    let path=preference_file();
                    selection.tasks.spawn(async move {
                        let reply=session.request(ControlCommand::StartAudioEngine {config:config.clone()}).await;
                        let started=matches!(&reply, Ok(ControlResult::AudioRuntime{runtime}) if runtime.state=="running");
                        audio_status(reply,status);
                        if started {
                            selection.saved.set(Some(config.clone()));
                            if let Some(path)=path {
                                match blocking(move ||write_preference(path,config)).await {
                                    Ok(Ok(()))=>{}
                                    Ok(Err(error))=>status.set(format!("Audio started · Could not save preferences · {error}")),
                                    Err(error)=>status.set(error.to_string()),
                                }
                            }
                        }
                        selection.changing.set(false);
                    });
                }))
                .child(action("Stop audio", move || {
                    if selection.changing.get_untracked(){return;}
                    selection.changing.set(true);
                    let session = Arc::clone(&stop);
                    let studio=studio.clone();
                    selection.tasks.spawn(async move {
                        if let Err(e)=studio.finish_capture().await {
                            selection.changing.set(false);
                            status.set(e);
                            return;
                        }
                        audio_status(
                            session.request(ControlCommand::StopAudioEngine).await,
                            status,
                        );
                        selection.changing.set(false);
                    });
                }))
                .child(action("Audio status", move || {
                    let session = Arc::clone(&inspect);
                    selection.tasks.spawn(async move {
                        let reply = session.request(ControlCommand::AudioEngineSnapshot).await;
                        if let Ok(ControlResult::AudioRuntime { runtime }) = &reply
                            && runtime.state == "running"
                        {
                            let callbacks = session.host.telemetry().callback_generation;
                            status.set(crate::i18n::formatted(
                                "{rate} Hz · {size} output frames · {callbacks} callbacks · {xruns} XRUNs",
                                &[
                                    ("rate", runtime.output_sample_rate.unwrap_or_default().to_string()),
                                    ("size", runtime.output_buffer_size.unwrap_or_default().to_string()),
                                    ("callbacks", callbacks.to_string()),
                                    ("xruns", runtime.xruns.to_string()),
                                ],
                            ));
                        } else {
                            audio_status(reply, status);
                        }
                    });
                })),
        )
}

fn device_list(selection: Selection, input: bool) -> impl IntoElement {
    dynamic(move || {
        let devices = selection
            .devices
            .get()
            .map(|dev| if input { dev.inputs } else { dev.outputs })
            .unwrap_or_default();
        let target = if input {
            selection.input
        } else {
            selection.output
        };
        let active = target.get();
        let label = if input { "Input" } else { "Output" };
        view()
            .flex_row()
            .gap_2()
            .items_center()
            .child(crate::i18n::caption(label))
            .child(
                (devices.is_empty() && selection.devices.get().is_some())
                    .then(|| crate::i18n::caption("No devices available")),
            )
            .child(
                devices
                    .into_iter()
                    .map(|device| {
                        let label = if device.id == active {
                            format!("✓ {}", device.name)
                        } else {
                            device.name
                        };
                        action(label, move || {
                            target.set(device.id.clone());
                            if selection
                                .backend
                                .get_untracked()
                                .eq_ignore_ascii_case("asio")
                            {
                                selection.input.set(device.id.clone());
                                selection.output.set(device.id.clone());
                            }
                        })
                    })
                    .collect::<Vec<_>>(),
            )
    })
}

fn audio_status(reply: Result<ControlResult, String>, status: Signal<String>) {
    let message = match reply {
        Ok(ControlResult::AudioRuntime { runtime }) => {
            let state = match runtime.state.as_str() {
                "running" => crate::i18n::message("running"),
                "stopped" => crate::i18n::message("stopped"),
                _ => runtime.state,
            };
            crate::i18n::message("Audio {state} · {rate} Hz")
                .replace("{state}", &state)
                .replace(
                    "{rate}",
                    &runtime.sample_rate.unwrap_or_default().to_string(),
                )
        }
        Ok(ControlResult::Accepted) => crate::i18n::message("Audio stopped"),
        Ok(_) => "Unexpected audio device response".into(),
        Err(error) => error,
    };
    status.set(message);
}
