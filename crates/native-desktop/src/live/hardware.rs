use super::{
    Session,
    controls::{Sheet, Workspace, entry, field},
};
use crate::app::dialog;
use crate::i18n::message;
use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDeviceList, AudioEngineConfig, ControlCommand, ControlResult,
};
use heron_native_ui::choice;
use heron_project_document::live::{LiveEdit, RigEdit};
use nsh_core::prelude::*;
use std::rc::Rc;

// Only the uncommitted audio fields travel to the MIDI panel. MIDI edits
// update the show immediately, so Apply must start from its latest config.
#[derive(Clone, PartialEq)]
pub(super) struct Draft {
    name: String,
    rate: u32,
    audio: AudioEngineConfig,
}

#[derive(Clone, Copy)]
struct Choices {
    tasks: crate::tasks::WindowTasks,
    backends: Signal<Vec<AudioBackend>>,
    devices: Signal<Option<AudioDeviceList>>,
    backend: Signal<String>,
    input: Signal<String>,
    output: Signal<String>,
    buffer: Signal<u32>,
}
impl Choices {
    fn config(self, rate: u32) -> AudioEngineConfig {
        AudioEngineConfig {
            backend: self.backend.get_untracked(),
            input_device_id: self.input.get_untracked(),
            output_device_id: self.output.get_untracked(),
            buffer_size: self.buffer.get_untracked(),
            session_sample_rate: Some(rate),
        }
    }

    fn devices(self, s: Rc<Session>, backend: String, saved: Option<AudioEngineConfig>) {
        let old = saved.filter(|d| d.backend == backend);
        self.backend.set(backend.clone());
        self.devices.set(None);
        self.input.set(
            old.as_ref()
                .map_or_else(String::new, |d| d.input_device_id.clone()),
        );
        self.output.set(
            old.as_ref()
                .map_or_else(String::new, |d| d.output_device_id.clone()),
        );
        self.buffer.set(old.map_or(256, |d| d.buffer_size));
        self.tasks.spawn(async move {
            let response = s
                .audio
                .request(ControlCommand::ListAudioDevices {
                    backend: backend.clone(),
                })
                .await;
            if self.backend.get_untracked() != backend {
                return;
            }
            match response {
                Ok(ControlResult::AudioDevices { devices }) => {
                    for (chosen, list) in [
                        (self.input, &devices.inputs),
                        (self.output, &devices.outputs),
                    ] {
                        if chosen.get_untracked().is_empty()
                            && let Some(dev) =
                                list.iter().find(|d| d.is_default).or_else(|| list.first())
                        {
                            chosen.set(dev.id.clone());
                        }
                    }
                    self.devices.set(Some(devices));
                }
                Err(err) => s.status.set(err),
                _ => s
                    .status
                    .set(crate::i18n::message("Audio device list unavailable")),
            }
        });
    }
}
pub(super) fn choices(s: Rc<Session>, w: Workspace) -> impl IntoElement {
    let d = Choices {
        tasks: crate::tasks::WindowTasks::here(),
        backends: signal(Vec::new()),
        devices: signal(None),
        backend: signal(String::new()),
        input: signal(String::new()),
        output: signal(String::new()),
        buffer: signal(256),
    };
    let mut initial = s.current().map(|s| s.rig.config).unwrap_or_default();
    if let Some(draft) = w.device_draft.get_untracked() {
        w.device_draft.set(None);
        initial.name = draft.name;
        initial.sample_rate = draft.rate;
        if !draft.audio.backend.is_empty() {
            initial.audio = Some(draft.audio);
        }
    }
    let name = signal(initial.name);
    let rate = signal(initial.sample_rate);
    let load = s.clone();
    let selected = s.clone();
    let apply = s;
    d.tasks.spawn(async move {
        match load.audio.request(ControlCommand::ListAudioBackends).await {
            Ok(ControlResult::AudioBackends { backends }) => {
                let available: Vec<_> = backends.into_iter().filter(|b| b.available).collect();
                let preferred = initial.audio.as_ref().map(|v| &v.backend);
                let current = available
                    .iter()
                    .find(|a| Some(&a.id) == preferred)
                    .or_else(|| available.first())
                    .map(|a| a.id.clone());
                d.backends.set(available);
                if let Some(id) = current {
                    d.devices(load, id, initial.audio);
                }
            }
            Err(err) => load.status.set(err),
            _ => load.status.set(message("Audio backend list unavailable")),
        }
    });
    let apply = move || {
        let Ok(state) = apply.current() else { return };
        let mut config = state.rig.config;
        config.name = name.get_untracked().trim().into();
        config.sample_rate = rate.get_untracked();
        if let Some(c) = config.audio.as_mut() {
            c.session_sample_rate = Some(config.sample_rate);
        }
        let audio = d.config(config.sample_rate);
        if !audio.input_device_id.is_empty() || !audio.output_device_id.is_empty() {
            let Some(available) = d.devices.get_untracked() else {
                return;
            };
            if !available
                .inputs
                .iter()
                .any(|a| a.id == audio.input_device_id)
                || !available
                    .outputs
                    .iter()
                    .any(|a| a.id == audio.output_device_id)
            {
                apply
                    .status
                    .set(message("Select an available input and output"));
                return;
            }
            config.audio = Some(audio);
        }
        apply.run(move |s| async move {
            let rev = s.current()?.rig.revision;
            let op = s.operation();
            s.worker()?
                .with(move |d| d.edit(rev, &op, &[LiveEdit::Rig(RigEdit::Configure(config))]))
                .await?;
            w.sheet.set(None);
            Ok(())
        });
    };

    let device = move |label: &'static str, target: Signal<String>, input: bool| {
        field(
            label,
            dynamic(move || {
                let list = d.devices.with(|devices| {
                    let Some(devices) = devices else {
                        return Vec::new();
                    };
                    let entries = if input {
                        &devices.inputs
                    } else {
                        &devices.outputs
                    };
                    entries
                        .iter()
                        .map(|dev| (dev.id.clone(), dev.name.clone()))
                        .collect()
                });
                choice(message(label), list, target.get(), move |id| {
                    if d.backend.get_untracked().eq_ignore_ascii_case("asio") {
                        d.input.set(id.clone());
                        d.output.set(id);
                    } else {
                        target.set(id);
                    }
                })
            }),
        )
    };
    view()
        .gap(px(12.))
        .child(field("Show name", entry("Show name", name, w)))
        .child(field(
            "Sample rate",
            dynamic(move || {
                choice(
                    message("Sample rate"),
                    [44100, 48000, 88200, 96000, 176400, 192000]
                        .into_iter()
                        .map(|hz| (hz.to_string(), format!("{} kHz", hz as f32 / 1000.)))
                        .collect(),
                    rate.get().to_string(),
                    move |key| {
                        if let Ok(hz) = key.parse() {
                            rate.set(hz)
                        }
                    },
                )
            }),
        ))
        .child(field(
            "Backend",
            dynamic(move || {
                let selected = selected.clone();
                choice(
                    message("Backend"),
                    d.backends.with(|items| {
                        items
                            .iter()
                            .map(|b| (b.id.clone(), b.label.clone()))
                            .collect()
                    }),
                    d.backend.get(),
                    move |id| {
                        let saved = selected.current().ok().and_then(|s| s.rig.config.audio);
                        d.devices(selected.clone(), id, saved)
                    },
                )
            }),
        ))
        .child(device("Input", d.input, true))
        .child(device("Output", d.output, false))
        .child(field(
            "Buffer",
            dynamic(move || {
                choice(
                    message("Buffer"),
                    [64, 128, 256, 512, 1024]
                        .into_iter()
                        .map(|n| {
                            (
                                n.to_string(),
                                crate::i18n::formatted(
                                    "{count} frames",
                                    &[("count", n.to_string())],
                                ),
                            )
                        })
                        .collect(),
                    d.buffer.get().to_string(),
                    move |key| {
                        if let Ok(n) = key.parse() {
                            d.buffer.set(n)
                        }
                    },
                )
            }),
        ))
        .child(
            dialog::actions()
                .justify_between()
                .child(dialog::secondary("MIDI inputs and mappings", move || {
                    let rate = rate.get_untracked();
                    w.device_draft.set(Some(Draft {
                        name: name.get_untracked(),
                        rate,
                        audio: d.config(rate),
                    }));
                    w.sheet.set(Some(Sheet::Midi))
                }))
                .child(dialog::primary("Apply to show", apply)),
        )
}
