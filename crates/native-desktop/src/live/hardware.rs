use super::Session;
use crate::app::action;
use crate::i18n::message;
use heron_dsp_runtime::protocol::{
    AudioBackend, AudioDeviceList, AudioEngineConfig, ControlCommand, ControlResult,
};
use heron_project_document::live::{LiveEdit, RigEdit};
use nsh_core::{element::input, prelude::*};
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
pub(super) fn choices(s: Rc<Session>, w: super::controls::Workspace) -> impl IntoElement {
    let d = Choices {
        tasks: crate::tasks::WindowTasks::here(),
        backends: signal(Vec::new()),
        devices: signal(None),
        backend: signal(String::new()),
        input: signal(String::new()),
        output: signal(String::new()),
        buffer: signal(256),
    };
    let state = s.current().ok();
    let name = signal(
        state
            .as_ref()
            .map(|s| s.rig.config.name.clone())
            .unwrap_or_default(),
    );
    let rate = signal(state.as_ref().map_or(48000, |s| s.rig.config.sample_rate));
    let load = s.clone();
    let selected = s.clone();
    let apply = s;
    d.tasks.spawn(async move {
        match load.audio.request(ControlCommand::ListAudioBackends).await {
            Ok(ControlResult::AudioBackends { backends }) => {
                let available: Vec<_> = backends.into_iter().filter(|b| b.available).collect();
                let preferred = load
                    .current()
                    .ok()
                    .and_then(|st| st.rig.config.audio)
                    .map(|v| v.backend);
                let current = available
                    .iter()
                    .find(|a| Some(&a.id) == preferred.as_ref())
                    .or_else(|| available.first())
                    .map(|a| a.id.clone());
                d.backends.set(available);
                if let Some(id) = current {
                    d.devices(load, id);
                }
            }
            Err(err) => load.status.set(err),
            _ => load.status.set(message("Audio backend list unavailable")),
        }
    });
    view()
        .gap_2()
        .child(crate::i18n::caption("Show name"))
        .child(
            input()
                .value(name)
                .border_1()
                .border_color(rgb(heron_native_ui::palette().border))
                .p(px(5.))
                .on_change(move |v: &str| name.set(v.into())),
        )
        .child(crate::i18n::caption("Sample rate"))
        .child(dynamic(move || {
            view()
                .flex_row()
                .gap_1()
                .child([44100, 48000, 88200, 96000, 176400, 192000].map(|hz| {
                    let selected = rate.get() == hz;
                    action(
                        format!("{}{}k", if selected { "✓ " } else { "" }, hz as f32 / 1000.),
                        move || rate.set(hz),
                    )
                    .into_element()
                }))
        }))
        .child(dynamic(move || {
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
                        let mut config = state.rig.config;
                        config.name = name.get_untracked().trim().into();
                        config.sample_rate = rate.get_untracked();
                        if let Some(c) = config.audio.as_mut() {
                            c.session_sample_rate = Some(config.sample_rate);
                        }
                        let input = d.input.get_untracked();
                        let output = d.output.get_untracked();
                        if !input.is_empty() || !output.is_empty() {
                            let Some(available) = d.devices.get_untracked() else {
                                return;
                            };
                            if !available.inputs.iter().any(|a| a.id == input)
                                || !available.outputs.iter().any(|a| a.id == output)
                            {
                                apply
                                    .status
                                    .set(message("Select an available input and output"));
                                return;
                            }
                            config.audio = Some(AudioEngineConfig {
                                backend: d.backend.get_untracked(),
                                input_device_id: input,
                                output_device_id: output,
                                buffer_size: d.buffer.get_untracked(),
                                session_sample_rate: Some(config.sample_rate),
                            });
                        }
                        apply.run(move |s| async move {
                            let rev = s.current()?.rig.revision;
                            let op = s.operation();
                            s.worker()?
                                .with(move |d| {
                                    d.edit(rev, &op, &[LiveEdit::Rig(RigEdit::Configure(config))])
                                })
                                .await?;
                            w.sheet.set(None);
                            Ok(())
                        });
                    }))
                    .into_element(),
            );
            view().gap_2().child(rows)
        }))
}
