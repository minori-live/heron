mod latency;
use std::{io, path::PathBuf, sync::Arc};

use crate::i18n::{caption, formatted, message};
use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDevice, AudioDeviceList, AudioEngineConfig, AudioRuntime, ControlCommand,
    ControlResult,
};
use heron_native_ui::{feedback, motion, palette};
use nsh_core::element::{KeyframeAnimation, Keyframes, reduce_motion};
use nsh_core::prelude::*;

use crate::{
    app::{action, form_row as row, settings_choice},
    audio::AudioSession,
};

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
    discovery: Signal<u64>,
    refreshing: Signal<bool>,
}

impl Selection {
    fn query(self, session: Arc<AudioSession>, backend: String, status: Signal<String>) {
        let request = self.discovery.get_untracked().wrapping_add(1);
        self.discovery.set(request);
        self.refreshing.set(true);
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
            // Arrowing back to a previous backend may leave two queries for it.
            if self.discovery.get_untracked() != request {
                return;
            }
            self.refreshing.set(false);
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
    starting: Signal<bool>,
    session: Arc<AudioSession>,
    studio: std::rc::Rc<crate::studio::Session>,
    runtime: Signal<Option<AudioRuntime>>,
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
        discovery: signal(0),
        refreshing: signal(false),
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
        starting.set(true);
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
                        starting.set(false);
                        selection.changing.set(false);
                    });
    });
    let choose = Arc::clone(&session);
    let stop = Arc::clone(&session);
    let inspect = Arc::clone(&session);
    let measure = session.clone();
    let refresh = session.clone();
    let backends = dynamic(move || {
        let options = selection.backends.get();
        let asio = options.iter().any(|b| b.id.eq_ignore_ascii_case("asio"));
        let rows = options
            .into_iter()
            .map(|b| {
                let choose = choose.clone();
                let id = b.id.clone();
                let current = computed(move || selection.backend.with(|selected| selected == &id));
                let (label, platform, hint) = match b.id.as_str() {
                    "wasapi" => ("WASAPI", "Windows", "Windows shared and exclusive audio"),
                    "asio" => ("ASIO®", "Windows", "Low-latency professional audio drivers"),
                    "coreaudio" => ("CoreAudio", "macOS", "Native macOS audio device layer"),
                    "alsa" => ("ALSA", "Linux", "Native Linux audio device layer"),
                    "mock" => (
                        "Mock",
                        "No hardware",
                        "Runs the engine without real audio devices",
                    ),
                    _ => (b.label.as_str(), "", "System devices and hardware audio"),
                };
                let title = if platform.is_empty() {
                    label.to_owned()
                } else {
                    format!("{} · {}", message(label), message(platform))
                };
                nsh_base::radio()
                    .group()
                    .cursor_pointer()
                    .min_h(px(24.))
                    .checked(current)
                    .accessibility_label(title.clone())
                    .on_change(move |_: &bool| {
                        selection.query(choose.clone(), b.id.clone(), status)
                    })
                    .child(
                        view()
                            .flex_row()
                            .gap(px(8.))
                            .child(
                                view()
                                    .mt(px(1.))
                                    .w(px(12.))
                                    .h(px(12.))
                                    .rounded(px(6.))
                                    .border_1()
                                    .style_with(motion::fast)
                                    .border_color(move || {
                                        rgb(if current.get() {
                                            palette().action
                                        } else {
                                            palette().strong
                                        })
                                    })
                                    .group_focus_visible(feedback::focus_ring)
                                    .group_hover(|s| {
                                        s.border_color(|| rgb(palette().action))
                                            .bg(|| rgb(palette().daw_hover))
                                    })
                                    .group_active(|s| s.bg(|| rgb(palette().daw_raised)))
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        view()
                                            .w(px(6.))
                                            .h(px(6.))
                                            .rounded(px(3.))
                                            .style_with(motion::fast)
                                            .opacity(
                                                move || if current.get() { 1_f32 } else { 0_f32 },
                                            )
                                            .bg(|| rgb(palette().action)),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .child(
                                        text(title)
                                            .text_size(px(9.))
                                            .line_height(px(13.5))
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        caption(hint)
                                            .text_size(px(7.))
                                            .line_height(px(10.5))
                                            .text_color(|| rgb(palette().muted)),
                                    ),
                            ),
                    )
            })
            .collect::<Vec<_>>();
        view()
            .child(
                caption("Audio backend")
                    .mb(px(8.))
                    .text_size(px(9.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                nsh_base::radio_group()
                    .accessibility_label(message("Audio backend"))
                    .gap(px(12.))
                    .child(rows),
            )
            .child(asio.then(asio_notice))
    });
    let refresh_devices = refresh_button(
        selection.refreshing,
        move || selection.backend.get().is_empty() || selection.changing.get(),
        move || selection.query(refresh.clone(), selection.backend.get_untracked(), status),
    );
    let device = move |input| {
        view()
            .mt(px(12.))
            .gap(px(7.))
            .child(field_label("Device"))
            .child(device_list(selection, input))
    };
    let buffer = dynamic(move || {
        settings_choice(
            false,
            message("I/O buffer size"),
            [32, 64, 128, 256, 512, 1024, 2048]
                .map(|size| {
                    (
                        size.to_string(),
                        formatted("{size} samples", &[("size", size.to_string())]),
                    )
                })
                .to_vec(),
            selection.buffer.get().to_string(),
            move |n| {
                if let Ok(v) = n.parse() {
                    selection.buffer.set(v)
                }
            },
        )
    });
    view()
        .child(row(
            "Backend",
            "Select the host API used by the native audio engine.",
            backends,
        ))
        .child(row(
            "Output device",
            "Select the CPAL device used for monitoring and playback.",
            view().child(refresh_devices).child(device(false)),
        ))
        .child(row(
            "Input device",
            "Select the CPAL device used for recording.",
            device(true),
        ))
        .child(row(
            "I/O buffer size",
            "Smaller buffers reduce latency but require more CPU headroom.",
            view().max_w(px(220.)).gap(px(7.)).child(field_label("Samples")).child(buffer),
        ))
        .child(latency::readout(runtime))
        .child(latency::panel(measure, selection, status))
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

pub(crate) fn refresh_button(
    scanning: Signal<bool>,
    blocked: impl Fn() -> bool + 'static,
    refresh: impl Fn() + 'static,
) -> impl IntoElement {
    feedback::ghost(nsh_base::button())
        .self_start()
        .min_h(px(24.))
        .rounded(px(6.))
        .justify_center()
        .accessibility_label(message("Refresh devices"))
        .disabled(move || scanning.get() || blocked())
        .on_press(refresh)
        .child(
            view()
                .flex_row()
                .gap(px(5.))
                .items_center()
                .child(
                    view()
                        .size(px(12.))
                        .style_with(move |s| {
                            if scanning.get() && !reduce_motion() {
                                s.animation(KeyframeAnimation::new(Keyframes::Spin).duration(800.))
                            } else {
                                s
                            }
                        })
                        .child(dynamic(refresh_icon)),
                )
                .child(
                    text(move || {
                        message(if scanning.get() {
                            "Scanning…"
                        } else {
                            "Refresh devices"
                        })
                    })
                    .text_size(px(8.))
                    .text_color(move || {
                        rgb(if scanning.get() {
                            palette().faint
                        } else {
                            palette().action
                        })
                    }),
                ),
        )
}

fn refresh_icon() -> impl IntoElement {
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#{:06x}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 0 1 15-6l3 3m0-6v6h-6m6 3a9 9 0 0 1-15 6l-3-3m0 6v-6h6"/></svg>"##,
        palette().action,
    );
    nsh_core::element::svg(nsh_core::element::ImageSrc::svg_markup(&data))
        .w(px(12.))
        .h(px(12.))
}

fn field_label(label: &'static str) -> impl IntoElement {
    text(move || message(label).to_uppercase())
        .text_size(px(7.))
        .letter_spacing(px(0.56))
        .line_height(px(8.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(|| rgb(palette().muted))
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
            return view()
                .h(px(32.))
                .px(px(12.))
                .rounded(px(10.))
                .bg(|| rgb(palette().daw_hover))
                .justify_center()
                .child(
                    caption(if input {
                        "No CPAL input devices"
                    } else {
                        "No CPAL output devices"
                    })
                    .text_size(px(9.))
                    .text_color(|| rgb(palette().muted)),
                )
                .into_element();
        }
        settings_choice(
            false,
            crate::i18n::message(if input {
                "Input device"
            } else {
                "Output device"
            }),
            list.into_iter()
                .map(|d| {
                    let label = if d.is_default {
                        format!("{} · {}", d.name, message("Default"))
                    } else {
                        d.name
                    };
                    (d.id, label)
                })
                .collect(),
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

pub(crate) fn asio_notice() -> impl IntoElement {
    view().child(cfg!(windows).then(|| {
        view()
            .mt(px(12.))
            .px(px(14.))
            .py(px(13.))
            .style_with(|s| {
                if window().width.0 <= 680. {
                    s
                } else {
                    s.flex_row().items_center()
                }
            })
            .gap(px(14.))
            .rounded(px(16.))
            .border_1()
            .border_color(|| rgb(palette().border))
            .border_l(px(3.))
            .border_l_color(|| rgb(palette().action))
            .bg(|| rgba(if dark() { 0xffffff0f } else { 0x1b1d230d }))
            .child(
                nsh_core::element::svg(nsh_core::element::ImageSrc::svg_markup(include_str!(
                    "../../../assets/branding/ASIO_Compatible_Logo_Steinberg.svg"
                )))
                .w(px(91.))
                .h(px(58.))
                .bg(rgb(0x101114)),
            )
            .child(
                view()
                    .style_with(|s| {
                        if window().width.0 <= 680. {
                            s
                        } else {
                            s.flex_1()
                        }
                    })
                    .gap(px(5.))
                    .child(
                        crate::i18n::caption("ASIO® compatibility")
                            .text_size(px(9.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(
                        text(
                            "ASIO is a registered trademark of Steinberg Media Technologies GmbH.",
                        )
                        .text_size(px(8.))
                        .line_height(px(12.))
                        .text_color(|| rgb(heron_native_ui::palette().muted)),
                    ),
            )
    }))
}
