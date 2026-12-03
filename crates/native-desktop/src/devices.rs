mod latency;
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
    apply: Signal<u64>,
    can_apply: Signal<bool>,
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
    let current = apply.get_untracked();
    let applying = session.clone();
    effect(move || {
        can_apply.set(
            !selection.changing.get()
                && !selection.input.get().is_empty()
                && !selection.output.get().is_empty(),
        )
    });
    effect(move || {
        if apply.get() == current {
            return;
        }
        let session = applying.clone();

        if selection.changing.get_untracked() {
            return;
        }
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
        let path = preference_file();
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
    });
    let choose = Arc::clone(&session);
    let stop = Arc::clone(&session);
    let inspect = Arc::clone(&session);
    let measure = session.clone();
    let refresh = session.clone();
    view().gap(px(1.))
        .child(crate::i18n::caption("Choose the host API, audio devices, and real-time I/O buffer.").text_size(px(13.)))
        .child(row("Backend","Select the host API used by the native audio engine.",dynamic(move||{
            let selected=selection.backend.get();let choose=choose.clone();
            view().gap(px(6.)).child(crate::i18n::caption("Audio backend").text_size(px(12.)).font_weight(FontWeight::SEMIBOLD)).child(selection.backends.get().into_iter().map(|b|{
                let choose=choose.clone();let current=b.id==selected;
                nsh_base::button().min_h(px(28.)).on_press(move||selection.query(choose.clone(),b.id.clone(),status))
                    .child(view().flex_row().gap(px(9.)).items_center().child(view().w(px(13.)).h(px(13.)).rounded(px(7.)).border_1().border_color(||rgb(heron_native_ui::palette().strong)).items_center().justify_center().child(current.then(||view().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(||rgb(heron_native_ui::palette().action))))).child(view().gap(px(2.)).child(text(b.label.clone()).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD)).child(text(crate::i18n::message(if b.label.contains("ASIO"){"Low-latency Windows audio drivers"}else if b.label.contains("Mock"){"Use the mock engine for routing and tests."}else{"System devices and hardware audio"})).text_size(px(10.)).text_color(||rgb(heron_native_ui::palette().subtle)))))
            }).collect::<Vec<_>>()).child(asio_notice())
        })))
        .child(row("Output device","Select the CPAL device used for monitoring and playback.",view().gap(px(10.)).child(action("Refresh devices",move||selection.query(refresh.clone(),selection.backend.get_untracked(),status))).child(device_list(selection,false))))
        .child(row("Input device","Select the CPAL device used for recording.",device_list(selection,true)))

        .child(row("I/O buffer size","Samples",dynamic(move||heron_native_ui::choice(crate::i18n::message("I/O buffer size"),
            [32,64,128,256,512,1024,2048].map(|size|(format!("{size}"),format!("{size}"))).to_vec(),selection.buffer.get().to_string(),move|n|if let Ok(v)=n.parse(){selection.buffer.set(v)}))))
        .child(latency::panel(measure,selection,status))

        .child(
            view()
                .flex_row()
                .gap_2()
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

fn row(title: &'static str, hint: &'static str, content: impl IntoElement) -> impl IntoElement {
    view()
        .py(px(25.))
        .gap(px(48.))
        .style_with(|s| {
            if window().width.0 < 920. {
                s
            } else {
                s.flex_row()
            }
        })
        .border_t_1()
        .border_color(|| rgb(heron_native_ui::palette().border))
        .child(
            view()
                .style_with(|s| {
                    if window().width.0 < 920. {
                        s
                    } else {
                        s.w(px(230.))
                    }
                })
                .gap_1()
                .child(
                    crate::i18n::caption(title)
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    crate::i18n::caption(hint)
                        .text_size(px(11.))
                        .text_color(|| rgb(heron_native_ui::palette().muted)),
                ),
        )
        .child(view().flex_1().min_w(px(0.)).child(content))
}
fn device_list(selection: Selection, input: bool) -> impl IntoElement {
    dynamic(move || {
        let list = selection
            .devices
            .get()
            .map(|d| if input { d.inputs } else { d.outputs })
            .unwrap_or_default();
        let target = if input {
            selection.input
        } else {
            selection.output
        };
        if list.is_empty() {
            return crate::i18n::caption("No devices available")
                .text_size(px(12.))
                .into_element();
        }
        heron_native_ui::choice(
            crate::i18n::message(if input {
                "Input device"
            } else {
                "Output device"
            }),
            list.into_iter().map(|d| (d.id, d.name)).collect(),
            target.get(),
            move |id| {
                target.set(id.clone());
                if selection
                    .backend
                    .get_untracked()
                    .eq_ignore_ascii_case("asio")
                {
                    selection.input.set(id.clone());
                    selection.output.set(id);
                }
            },
        )
        .into_element()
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

fn asio_notice() -> impl IntoElement {
    view().child(cfg!(windows).then(|| {
        view()
            .mt(px(12.))
            .p(px(14.))
            .flex_row()
            .gap(px(14.))
            .items_center()
            .rounded(px(8.))
            .bg(|| rgb(heron_native_ui::palette().sunken))
            .child(
                nsh_core::element::svg(nsh_core::element::ImageSrc::svg_markup(include_str!(
                    "../../../packages/ui/src/assets/ASIO_Compatible_Logo_Steinberg_BW.svg"
                )))
                .w(px(96.))
                .h(px(62.)),
            )
            .child(
                view()
                    .flex_1()
                    .gap(px(4.))
                    .child(
                        crate::i18n::caption("ASIO® compatibility")
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(
                        text(
                            "ASIO is a registered trademark of Steinberg Media Technologies GmbH.",
                        )
                        .text_size(px(10.))
                        .text_color(|| rgb(heron_native_ui::palette().muted)),
                    ),
            )
    }))
}
