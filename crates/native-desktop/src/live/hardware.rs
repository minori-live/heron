use super::Session;
use crate::app::action;
use crate::i18n::message;
use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDeviceList, AudioEngineConfig, ControlCommand, ControlResult,
};
use heron_project_document::live::{LiveEdit, RigEdit};
use nsh_core::prelude::*;
use std::rc::Rc;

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
    fn devices(self, s: Rc<Session>, backend: String) {
        let old = s
            .state
            .get_untracked()
            .and_then(|s| s.rig.config.audio)
            .filter(|d| d.backend == backend);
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
                Ok(ControlResult::AudioDevices { devices }) => self.devices.set(Some(devices)),
                Err(err) => s.status.set(err),
                _ => s
                    .status
                    .set(crate::i18n::message("Audio device list unavailable")),
            }
        });
    }
}
pub(super) fn choices(s: Rc<Session>) -> impl IntoElement {
    let d = Choices {
        tasks: crate::tasks::WindowTasks::here(),
        backends: signal(Vec::new()),
        devices: signal(None),
        backend: signal(String::new()),
        input: signal(String::new()),
        output: signal(String::new()),
        buffer: signal(256),
    };
    let expand = signal(false);
    let load = s.clone();
    let selected = s.clone();
    let apply = s.clone();
    view()
        .gap_2()
        .child(dynamic(move || {
            s.state.get().filter(|state| !state.running).map(|state| {
                let current = state.rig.config.audio.as_ref().map_or_else(
                    || message("Choose audio devices"),
                    |c| {
                        format!(
                            "{} · {} · {} · {}",
                            message("Audio"),
                            c.backend,
                            c.output_device_id,
                            message("{count} frames")
                                .replace("{count}", &c.buffer_size.to_string())
                        )
                    },
                );
                let load = load.clone();
                action(current, move || {
                    let next = !expand.get_untracked();
                    expand.set(next);
                    if !next {
                        return;
                    }
                    let load = load.clone();
                    d.tasks.spawn(async move {
                        match load.audio.request(ControlCommand::ListAudioBackends).await {
                            Ok(ControlResult::AudioBackends { backends }) => {
                                d.backends
                                    .set(backends.into_iter().filter(|b| b.available).collect());
                                let preferred = load
                                    .state
                                    .get_untracked()
                                    .and_then(|state| state.rig.config.audio)
                                    .map(|c| c.backend);
                                if let Some(backend) = preferred {
                                    d.devices(load.clone(), backend)
                                }
                            }
                            Err(err) => load.status.set(err),
                            _ => load
                                .status
                                .set(crate::i18n::message("Audio backend list unavailable")),
                        }
                    });
                })
            })
        }))
        .child(dynamic(move || {
            if !expand.get() || selected.state.get().is_none_or(|state| state.running) {
                return None;
            }
            let backend = d.backend.get();
            let list = d.devices.get().unwrap_or(AudioDeviceList {
                inputs: vec![],
                outputs: vec![],
            });
            let mut rows = Vec::new();
            let choices = d
                .backends
                .get()
                .into_iter()
                .map(|b| {
                    let s = selected.clone();
                    let name = if b.id == backend {
                        format!("✓ {}", b.label)
                    } else {
                        b.label
                    };
                    action(name, move || d.devices(s.clone(), b.id.clone())).into_element()
                })
                .collect::<Vec<_>>();
            rows.push(
                view()
                    .flex_row()
                    .gap_2()
                    .child(crate::i18n::caption("Backend"))
                    .child(choices)
                    .into_element(),
            );
            for (label, target, devices) in [
                ("Input", d.input, list.inputs),
                ("Output", d.output, list.outputs),
            ] {
                let choices = devices
                    .into_iter()
                    .map(|dev| {
                        let name = if dev.id == target.get() {
                            format!("✓ {}", dev.name)
                        } else {
                            dev.name
                        };
                        action(name, move || {
                            target.set(dev.id.clone());
                            if d.backend.get_untracked().eq_ignore_ascii_case("asio") {
                                d.input.set(dev.id.clone());
                                d.output.set(dev.id.clone());
                            }
                        })
                        .into_element()
                    })
                    .collect::<Vec<_>>();
                rows.push(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(text(message(label)))
                        .child(choices)
                        .into_element(),
                );
            }
            let choices = [64, 128, 256, 512, 1024]
                .into_iter()
                .map(|n| {
                    action(
                        if d.buffer.get() == n {
                            format!("✓ {n}")
                        } else {
                            n.to_string()
                        },
                        move || d.buffer.set(n),
                    )
                })
                .collect::<Vec<_>>();
            let apply = apply.clone();
            rows.push(
                view()
                    .flex_row()
                    .gap_2()
                    .child(crate::i18n::caption("Buffer"))
                    .child(choices)
                    .child(action("Apply to show", move || {
                        let Ok(state) = apply.current() else { return };
                        let Some(available) = d.devices.get_untracked() else {
                            return;
                        };
                        let input = d.input.get_untracked();
                        let output = d.output.get_untracked();
                        if !available.inputs.iter().any(|a| a.id == input)
                            || !available.outputs.iter().any(|a| a.id == output)
                        {
                            apply
                                .status
                                .set(crate::i18n::message("Select an available input and output"));
                            return;
                        }
                        let mut config = state.rig.config;
                        config.audio = Some(AudioEngineConfig {
                            backend: d.backend.get_untracked(),
                            input_device_id: input,
                            output_device_id: output,
                            buffer_size: d.buffer.get_untracked(),
                            session_sample_rate: Some(config.sample_rate),
                        });
                        apply.edit(vec![LiveEdit::Rig(RigEdit::Configure(config))]);
                        expand.set(false);
                    }))
                    .into_element(),
            );
            Some(view().gap_2().child(rows))
        }))
}
