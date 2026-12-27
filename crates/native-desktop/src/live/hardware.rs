use super::{
    Session,
    controls::{Sheet, Workspace, check, entry, field},
};
use crate::{
    app::dialog,
    i18n::{caption, message},
};
use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDeviceList, AudioEngineConfig, ControlCommand, ControlResult,
};
use heron_native_ui::{choice, form_choice, palette};
use heron_project_document::live::{LiveEdit, RigEdit};
use nsh_core::prelude::*;
use std::{collections::BTreeMap, rc::Rc};

// A visit to MIDI mappings can edit the show. Keep just the uncommitted
// device edits and merge them into the latest configuration on Save.
#[derive(Clone, PartialEq)]
pub(super) struct Draft {
    rate: u32,
    backend: String,
    input: String,
    output: String,
    buffer: String,
    midi: BTreeMap<String, bool>,
}

#[derive(Clone, Copy)]
struct Choices {
    tasks: crate::tasks::WindowTasks,
    backends: Signal<Vec<AudioBackend>>,
    devices: Signal<Option<AudioDeviceList>>,
    rate: Signal<u32>,
    backend: Signal<String>,
    input: Signal<String>,
    output: Signal<String>,
    buffer: Signal<String>,
    midi: Signal<BTreeMap<String, bool>>,
    error: Signal<String>,
    scanning: Signal<bool>,
    generation: Signal<u64>,
}

impl Choices {
    fn draft(self) -> Draft {
        Draft {
            rate: self.rate.get(),
            backend: self.backend.get(),
            input: self.input.get(),
            output: self.output.get(),
            buffer: self.buffer.get(),
            midi: self.midi.get(),
        }
    }

    fn refresh(self, s: Rc<Session>) {
        let backend = self.backend.get_untracked();
        let generation = self.generation.get_untracked() + 1;
        self.generation.set(generation);
        self.devices.set(None);
        self.error.set(String::new());
        self.scanning.set(true);
        self.tasks.spawn(async move {
            if !backend.is_empty() {
                let result = s
                    .audio
                    .request(ControlCommand::ListAudioDevices { backend })
                    .await;
                if self.generation.get_untracked() != generation {
                    return;
                }
                match result {
                    Ok(ControlResult::AudioDevices { devices }) => self.devices.set(Some(devices)),
                    Err(err) => self.error.set(err),
                    _ => self.error.set(message("Audio device list unavailable")),
                }
            }
            let result = s.audio.request(ControlCommand::MidiInputSnapshot).await;
            if self.generation.get_untracked() != generation {
                return;
            }
            match result {
                Ok(ControlResult::MidiInputSnapshot { midi_input }) => {
                    s.midi_ports.set(midi_input.ports)
                }
                Err(err) => self.error.set(err),
                _ => self.error.set(message("Could not read MIDI ports")),
            }
            self.scanning.set(false);
        });
    }

    fn backends(self, session: Rc<Session>) -> impl IntoElement {
        let busy = session.busy;
        dynamic(move || {
            let current = self.backend.get();
            let mut options = self.backends.get();
            if !current.is_empty() && !options.iter().any(|item| item.id == current) {
                options.push(AudioBackend {
                    id: current.clone(),
                    label: current.clone(),
                    available: false,
                });
            }
            let asio = options
                .iter()
                .any(|item| item.id.eq_ignore_ascii_case("asio"));
            let empty = options.is_empty();
            let mut radios = nsh_base::radio_group()
                .accessibility_label(message("Audio backend"))
                .gap(px(12.));
            for backend in options {
                let selected = current == backend.id;
                let session = session.clone();
                let description = match backend.id.to_ascii_lowercase().as_str() {
                    "wasapi" => "Windows shared and exclusive audio",
                    "asio" => "Low-latency professional audio drivers",
                    "coreaudio" => "Native macOS audio device layer",
                    "alsa" => "Native Linux audio device layer",
                    "mock" => "Runs the engine without real audio devices",
                    _ => "",
                };
                let mut label = if backend.id.eq_ignore_ascii_case("asio") {
                    "ASIO®".into()
                } else {
                    backend.label
                };
                if !backend.available {
                    label.push_str(&format!(" ({})", message("Missing")));
                }
                radios = radios.child(
                    nsh_base::radio()
                        .checked(selected)
                        .disabled(move || busy.get() || !backend.available)
                        .accessibility_label(label.clone())
                        .on_change(move |checked: &bool| {
                            if *checked && !selected {
                                self.backend.set(backend.id.clone());
                                self.input.set(String::new());
                                self.output.set(String::new());
                                self.refresh(session.clone());
                            }
                        })
                        .min_h(px(24.))
                        .flex_row()
                        .gap(px(8.))
                        .items_start()
                        .child(
                            view()
                                .mt(px(1.))
                                .size(px(12.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(rgb(if selected {
                                    palette().action
                                } else {
                                    palette().strong
                                }))
                                .items_center()
                                .justify_center()
                                .child(selected.then(|| {
                                    view()
                                        .size(px(6.))
                                        .rounded(px(3.))
                                        .bg(rgb(palette().action))
                                })),
                        )
                        .child(
                            view()
                                .flex_1()
                                .child(text(label).text_size(px(9.)).line_height(px(14.)))
                                .child(
                                    caption(description)
                                        .text_size(px(7.))
                                        .line_height(px(11.))
                                        .text_color(rgb(palette().muted)),
                                ),
                        ),
                );
            }
            view()
                .child(
                    view()
                        .gap(px(8.))
                        .child(
                            caption("Audio backend")
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(radios),
                )
                .child(empty.then(|| {
                    text(move || {
                        message(if self.scanning.get() {
                            "Scanning cpal hosts…"
                        } else {
                            "No CPAL audio backend is available."
                        })
                    })
                    .text_size(px(9.))
                }))
                .child(asio.then(crate::devices::asio_notice))
        })
    }

    fn device(self, input: bool) -> impl IntoElement {
        let target = if input { self.input } else { self.output };
        let label = if input {
            "Input device"
        } else {
            "Output device"
        };
        view()
            .gap(px(7.))
            .child(
                text(message("Device").to_uppercase())
                    .text_color(rgb(palette().subtle))
                    .text_size(px(7.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(dynamic(move || {
                let selected = target.get();
                let mut list = vec![(
                    String::new(),
                    message(if input {
                        "Choose an input"
                    } else {
                        "Choose an output"
                    }),
                )];
                self.devices.with(|devices| {
                    if let Some(devices) = devices {
                        let entries = if input {
                            &devices.inputs
                        } else {
                            &devices.outputs
                        };
                        list.extend(entries.iter().map(|dev| (dev.id.clone(), dev.name.clone())));
                    }
                });
                if !list.iter().any(|(id, _)| id == &selected) {
                    list.insert(
                        1,
                        (
                            selected.clone(),
                            format!("{} ({})", selected, message("Missing")),
                        ),
                    );
                }
                let disabled = self.devices.with(Option::is_none);
                view()
                    .disabled(disabled)
                    .style_with(move |s| if disabled { s.opacity(0.55) } else { s })
                    .child(choice(message(label), list, selected, move |id| {
                        if self.backend.get_untracked().eq_ignore_ascii_case("asio") {
                            self.input.set(id.clone());
                            self.output.set(id);
                        } else {
                            target.set(id);
                        }
                    }))
            }))
    }

    fn midi(self, s: Rc<Session>, enabled: Vec<String>) -> impl IntoElement {
        dynamic(move || {
            let mut ports = s.midi_ports.get();
            for id in &enabled {
                if !ports.iter().any(|p| &p.id == id) {
                    ports.push(heron_dsp_runtime::protocol::MidiInputPort {
                        id: id.clone(),
                        name: id.clone(),
                        connected: false,
                    });
                }
            }
            let empty = ports.is_empty();
            let mut rows = view().gap(px(12.));
            for port in ports {
                let name = if port.connected {
                    port.name
                } else {
                    format!("{} ({})", port.name, message("Missing"))
                };
                let id = port.id;
                let read = id.clone();
                let active = enabled.contains(&id);
                rows = rows.child(check(
                    name,
                    id.clone(),
                    move || self.midi.with(|m| m.get(&read).copied().unwrap_or(active)),
                    move |value| {
                        self.midi.update(|m| {
                            if value == active {
                                m.remove(&id);
                            } else {
                                m.insert(id.clone(), value);
                            }
                        })
                    },
                ));
            }
            rows.child(empty.then(|| {
                caption("No MIDI devices found")
                    .text_size(px(14.))
                    .text_color(rgb(palette().muted))
            }))
        })
    }
}

fn section(
    title: &'static str,
    description: &'static str,
    body: impl IntoElement,
) -> impl IntoElement {
    let p = palette();
    view()
        .py(px(16.))
        .gap(px(12.))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(
            view()
                .gap(px(6.))
                .child(
                    caption(title)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.)),
                )
                .child(
                    caption(description)
                        .text_size(px(9.))
                        .line_height(px(13.5))
                        .text_color(rgb(p.subtle)),
                ),
        )
        .child(body)
}

pub(super) fn choices(s: Rc<Session>, w: Workspace) -> impl IntoElement {
    let initial = s
        .current()
        .map(|state| state.rig.config)
        .unwrap_or_default();
    let saved = initial.audio.as_ref();
    let original = Draft {
        rate: initial.sample_rate,
        backend: saved.map(|a| a.backend.clone()).unwrap_or_default(),
        input: saved.map(|a| a.input_device_id.clone()).unwrap_or_default(),
        output: saved
            .map(|a| a.output_device_id.clone())
            .unwrap_or_default(),
        buffer: saved.map_or(256, |a| a.buffer_size).to_string(),
        midi: BTreeMap::new(),
    };
    let draft = w
        .device_draft
        .get_untracked()
        .unwrap_or_else(|| original.clone());
    w.device_draft.set(None);
    let d = Choices {
        tasks: crate::tasks::WindowTasks::here(),
        backends: signal(Vec::new()),
        devices: signal(None),
        rate: signal(draft.rate),
        backend: signal(draft.backend),
        input: signal(draft.input),
        output: signal(draft.output),
        buffer: signal(draft.buffer),
        midi: signal(draft.midi),
        error: signal(String::new()),
        scanning: signal(false),
        generation: signal(0),
    };
    let load = s.clone();
    d.tasks.spawn(async move {
        match load.audio.request(ControlCommand::ListAudioBackends).await {
            Ok(ControlResult::AudioBackends { backends }) => {
                d.backends
                    .set(backends.into_iter().filter(|b| b.available).collect());
            }
            Err(err) => d.error.set(err),
            _ => d.error.set(message("Audio backend list unavailable")),
        }
    });
    d.refresh(s.clone());
    let busy = s.busy;
    let apply = s.clone();
    let save = move || {
        let Ok(state) = apply.current() else { return };
        let mut config = state.rig.config;
        let draft = d.draft();
        config.sample_rate = draft.rate;
        if !draft.backend.is_empty() {
            let Some(buffer_size) = draft
                .buffer
                .parse::<u32>()
                .ok()
                .filter(|n| (16..=16384).contains(n))
            else {
                return;
            };
            if draft.input.is_empty() || draft.output.is_empty() {
                return;
            }
            config.audio = Some(AudioEngineConfig {
                backend: draft.backend,
                input_device_id: draft.input,
                output_device_id: draft.output,
                buffer_size,
                session_sample_rate: Some(draft.rate),
            });
        }
        for (id, enabled) in draft.midi {
            config.enabled_midi_devices.retain(|device| device != &id);
            if enabled {
                config.enabled_midi_devices.push(id);
            }
        }
        apply.run(move |s| async move {
            let rev = s.current()?.rig.revision;
            let op = s.operation();
            s.worker()?
                .with(move |d| d.edit(rev, &op, &[LiveEdit::Rig(RigEdit::Configure(config))]))
                .await?;
            w.sheet.set(None);
            Ok(())
        })
    };
    let refresh = s.clone();
    let disabled = move || {
        let draft = d.draft();
        busy.get()
            || draft == original
            || (!draft.backend.is_empty()
                && (draft.input.is_empty()
                    || draft.output.is_empty()
                    || !draft
                        .buffer
                        .parse::<u32>()
                        .is_ok_and(|n| (16..=16384).contains(&n))))
    };
    view()
        .child(section(
            "Backend",
            "Select the host API used by the native audio engine.",
            d.backends(s.clone()),
        ))
        .child(section(
            "Output device",
            "Choose the physical output saved with this Live document.",
            view()
                .gap(px(12.))
                .child(
                    view().items_start().child(
                        nsh_base::button()
                            .min_h(px(40.))
                            .justify_center()
                            .accessibility_label(message("Refresh devices"))
                            .disabled(move || busy.get() || d.scanning.get())
                            .on_press(move || d.refresh(refresh.clone()))
                            .child(
                                text(move || {
                                    message(if d.scanning.get() {
                                        "Scanning…"
                                    } else {
                                        "Refresh devices"
                                    })
                                })
                                .text_size(px(8.))
                                .text_color(rgb(palette().action)),
                            ),
                    ),
                )
                .child(d.device(false)),
        ))
        .child(section(
            "Input device",
            "Choose the physical input saved with this Live document.",
            d.device(true),
        ))
        .child(section(
            "I/O buffer size",
            "Smaller buffers reduce latency but require more CPU headroom.",
            view()
                .gap(px(16.))
                .child(field(
                    "Sample rate",
                    dynamic(move || {
                        form_choice(
                            message("Sample rate"),
                            [44100, 48000, 88200, 96000, 176400, 192000]
                                .into_iter()
                                .map(|hz| (hz.to_string(), format!("{hz} Hz")))
                                .collect(),
                            d.rate.get().to_string(),
                            move |key| {
                                if let Ok(rate) = key.parse() {
                                    d.rate.set(rate)
                                }
                            },
                        )
                    }),
                ))
                .child(field(
                    "Buffer size",
                    view()
                        .disabled(move || busy.get() || d.backend.with(String::is_empty))
                        .child(
                            entry("Buffer size", d.buffer, w)
                                .keyboard_type(nsh_core::KeyboardType::Number)
                                .font_family("Cascadia Mono")
                                .select_text_on_focus(true)
                                .on_key_down(move |event: &KeyEvent| {
                                    let step = match event.key.as_ref() {
                                        "ArrowUp" => 1,
                                        "ArrowDown" => -1,
                                        _ => return,
                                    };
                                    if let Ok(frames) = d.buffer.get_untracked().parse::<i32>() {
                                        d.buffer.set(
                                            frames
                                                .saturating_add(step)
                                                .clamp(16, 16384)
                                                .to_string(),
                                        );
                                    }
                                }),
                        ),
                )),
        ))
        .child(section(
            "MIDI devices",
            "Choose the physical MIDI inputs available to this Live document.",
            d.midi(s, initial.enabled_midi_devices),
        ))
        .child(when(
            move || !d.error.with(String::is_empty),
            move || {
                text(move || d.error.get())
                    .text_size(px(14.))
                    .text_color(rgb(palette().record))
            },
        ))
        .child(
            dialog::actions()
                .pt(px(16.))
                .justify_between()
                .child(dialog::secondary("MIDI inputs and mappings", move || {
                    w.device_draft.set(Some(d.draft()));
                    w.sheet.set(Some(Sheet::Midi))
                }))
                .child(dialog::primary("Save device setup", save).disabled(disabled)),
        )
}
