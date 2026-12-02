use std::{io, path::PathBuf, sync::Arc};

use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDevice, AudioDeviceList, AudioEngineConfig, ControlCommand, ControlResult,
};
use nsh_core::prelude::*;

use crate::{app::action, audio::AudioSession};

#[derive(Clone, Copy)]
struct Selection {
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
        spawn(async move {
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
                _ => status.set("Could not read the device list".into()),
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
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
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

pub fn panel(session: Arc<AudioSession>, status: Signal<String>) -> impl IntoElement {
    let selection = Selection {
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
    spawn(async move {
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
            _ => status.set("Could not read the audio backends".into()),
        }
    });
    let choose = Arc::clone(&session);
    let stop = Arc::clone(&session);
    view()
        .gap_2()
        .child(text("Audio device").text_lg())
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
            view().flex_row().items_center().gap_2().child(text("Buffer (frames)"))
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
                        status.set("Choose an input and an output device".into());
                        return;
                    }
                    selection.changing.set(true);
                    let path=preference_file();
                    spawn(async move {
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
                    spawn(async move {
                        audio_status(
                            session.request(ControlCommand::StopAudioEngine).await,
                            status,
                        );
                        selection.changing.set(false);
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
            .child(text(label))
            .child(
                (devices.is_empty() && selection.devices.get().is_some())
                    .then(|| text("No devices available")),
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
        Ok(ControlResult::AudioRuntime { runtime }) => format!(
            "Audio {} · {} Hz",
            runtime.state,
            runtime.sample_rate.unwrap_or_default()
        ),
        Ok(ControlResult::Accepted) => "Audio stopped".into(),
        Ok(_) => "Unexpected audio device response".into(),
        Err(error) => error,
    };
    status.set(message);
}
