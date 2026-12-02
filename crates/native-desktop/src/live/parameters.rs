use super::{Session, midi, runtime, worker::State};
use crate::i18n::message;
use crate::{app::action, audio::AudioSession, plugin_instance};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult, PluginParameter};
use heron_project_document::live::{Field, FieldValue};
use nsh_base::{SliderValue, slider};
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) async fn list(
    audio: &AudioSession,
    instance: &str,
) -> Result<Vec<PluginParameter>, String> {
    match audio
        .request(ControlCommand::PluginParameters {
            instance_id: instance.into(),
        })
        .await?
    {
        ControlResult::PluginParameters { parameters } => Ok(parameters
            .into_iter()
            .filter(|p| !p.hidden && !p.read_only && p.automatable)
            .collect()),
        _ => Err("The plug-in did not return its parameters".into()),
    }
}

async fn inspect(s: &Session, id: String) -> Result<(), String> {
    let active = s.active_ids.borrow().get(&id).cloned();
    let parameters = if let Some(instance) = active {
        list(&s.audio, &instance).await?
    } else {
        let rig = s.current()?.rig;
        let plugin = rig
            .plugins
            .iter()
            .find(|p| p.id == id)
            .ok_or("Missing plug-in slot")?;
        let instance = s.operation();
        runtime::load_slot(
            &s.audio,
            &rig,
            plugin,
            &instance,
            crate::arrangement::PROJECT_SAMPLE_RATE,
        )
        .await?;
        let params = list(&s.audio, &instance).await;
        if let Err(err) = plugin_instance::unload(&s.audio, &instance).await {
            s.retired.borrow_mut().insert(instance.clone(), instance);
            return Err(err);
        }
        params?
    };
    s.parameters.set(Some((id, parameters)));
    Ok(())
}

pub(super) fn panel(s: Rc<Session>, state: &State) -> impl IntoElement + use<> {
    let choices = state
        .rig
        .plugins
        .iter()
        .map(|p| {
            let id = p.id.clone();
            let s = s.clone();
            action(
                format!(
                    "{} · {}",
                    super::labels::channel(&state.rig, &p.channel),
                    message("Slot {number} parameters")
                        .replace("{number}", &(u64::from(p.slot) + 1).to_string())
                ),
                move || {
                    let id = id.clone();
                    s.run(move |s| async move { inspect(&s, id).await })
                },
            )
        })
        .collect::<Vec<_>>();
    let state = state.clone();
    view().gap_2().child(choices).child(dynamic(move || {
        let (id, metadata) = s.parameters.get()?;
        if !state.rig.plugins.iter().any(|p| p.id == id) {
            return None;
        }
        let close = s.clone();
        let mut panel = view().gap_1().child(action("Close parameters", move || {
            close.parameters.set(None)
        }));
        for p in metadata {
            let field = Field::PluginParameter {
                id: id.clone(),
                key: p.parameter_key,
            };
            let resolved = state.rig.fields.get(&field);
            let value = resolved
                .and_then(|r| match r.value {
                    FieldValue::Scalar(n) => Some(n),
                    _ => None,
                })
                .unwrap_or(p.value);
            let val = signal(value);
            let target = field.clone();
            let edit = s.clone();
            let units = p.units;
            let step = if p.step_count > 0 {
                (p.max_value - p.min_value) / f64::from(p.step_count)
            } else {
                (p.max_value - p.min_value) / 1000.
            };
            if step <= 0. {
                continue;
            }
            let mut row = view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text(p.title))
                .child(
                    slider()
                        .w(px(120.))
                        .min(p.min_value)
                        .max(p.max_value)
                        .step(step)
                        .value(move || Some(SliderValue::Single(val.get())))
                        .track_class("h-2 rounded bg-slate-700")
                        .thumb_class("size-4 rounded bg-white")
                        .on_change(move |v: &SliderValue| {
                            if let SliderValue::Single(n) = v {
                                val.set(*n)
                            }
                        })
                        .on_change_end(move |v: &SliderValue| {
                            if let SliderValue::Single(n) = v {
                                edit.set(target.clone(), Some(FieldValue::Scalar(*n)))
                            }
                        }),
                )
                .child(text(move || format!("{:.2} {units}", val.get())));
            if !state.running {
                if !state.rig.config.enabled_midi_devices.is_empty() {
                    let s = s.clone();
                    let target = field.clone();
                    row = row.child(action("MIDI Learn", move || {
                        let target = target.clone();
                        s.run(move |s| async move {
                            midi::configure(
                                &s.audio,
                                &s.current()?.rig.config.enabled_midi_devices,
                            )
                            .await?;
                            let _ = s.audio.host.drain_midi_control_events();
                            s.midi_learn.set(Some(target));
                            Ok(())
                        })
                    }));
                }
                if state.layer != "project" && resolved.is_some_and(|r| r.owner == state.layer) {
                    let s = s.clone();
                    row = row.child(action("Inherit", move || s.set(field.clone(), None)));
                }
            }
            panel = panel.child(row);
        }
        Some(panel)
    }))
}
