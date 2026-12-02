use super::{Session, worker::State};
use crate::app::action;
use crate::i18n::message;
use heron_project_document::live::*;
use nsh_base::{SliderValue, slider};
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) fn document(s: Rc<Session>, state: State) -> impl IntoElement {
    let slots = super::slots::rack(s.clone(), &state);
    let parameters = super::parameters::panel(s.clone(), &state);
    let midi = super::midi::panel(s.clone(), &state);
    let title = s
        .path
        .get()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let dirty = if state.dirty {
        format!(" · {}", message("unsaved"))
    } else {
        String::new()
    };
    let mode = message(if state.running { "Perform" } else { "Edit" });
    let mut file = Vec::new();
    for (label, redo) in [("Undo", false), ("Redo", true)] {
        if !state.running {
            let s = s.clone();
            file.push(action(label, move || s.history(redo)).into_element());
        }
    }
    let save = s.clone();
    file.push(action("Save", move || save.save()).into_element());
    let copy = s.clone();
    file.push(action("Save copy", move || copy.save_copy()).into_element());
    if !state.running {
        let close = s.clone();
        file.push(
            action(
                if state.dirty {
                    "Discard edits and close"
                } else {
                    "Close"
                },
                move || close.close(),
            )
            .into_element(),
        );
    }
    let mut layers = Vec::new();
    for layer in state
        .layers
        .iter()
        .filter(|l| !state.running || l.kind != "set")
    {
        let s = s.clone();
        let id = layer.id.clone();
        let label = super::labels::layer(layer);
        let name = if id == state.layer {
            format!("✓ {label}")
        } else {
            label
        };
        layers.push(action(name, move || s.select(id.clone())).into_element());
    }
    if !state.running {
        let set = s.clone();
        let numbering = state.layers.iter().filter(|l| l.kind == "set").count() + 1;
        layers.push(
            action("Add set", move || {
                set.edit(vec![LiveEdit::AddSet {
                    id: set.operation(),
                    name: message("Set {number}").replace("{number}", &numbering.to_string()),
                }])
            })
            .into_element(),
        );
        if let Some(parent) =
            state
                .layers
                .iter()
                .find(|l| l.id == state.layer)
                .and_then(|l| match l.kind.as_str() {
                    "set" => Some(l.id.clone()),
                    "patch" => l.parent.clone(),
                    _ => None,
                })
        {
            let patch = s.clone();
            let count = state
                .layers
                .iter()
                .filter(|l| l.parent.as_ref() == Some(&parent))
                .count()
                + 1;
            layers.push(
                action("Add patch", move || {
                    patch.edit(vec![LiveEdit::AddPatch {
                        id: patch.operation(),
                        set: parent.clone(),
                        name: message("Patch {number}").replace("{number}", &count.to_string()),
                    }])
                })
                .into_element(),
            );
        }
    }
    let mut performance = Vec::new();
    if state.running || s.owns_device.get() {
        let stop = s.clone();
        performance.push(
            action(
                if state.pending {
                    "Stop and discard volatile changes"
                } else {
                    "Stop Perform"
                },
                move || stop.run(move |s| async move { s.stop(state.pending).await }),
            )
            .into_element(),
        );
        if state.pending {
            let preview = s.clone();
            performance.push(
                action("Preview capture", move || {
                    preview.run(|s| async move { s.worker()?.with(|d| d.preview()).await })
                })
                .into_element(),
            );
        }
    } else if state
        .layers
        .iter()
        .any(|l| l.id == state.layer && l.kind != "set")
    {
        let play = s.clone();
        let layer = state.layer.clone();
        performance.push(
            action("Perform", move || {
                let l = layer.clone();
                play.run(move |s| async move { s.activate(l).await })
            })
            .into_element(),
        );
    }
    let mut strips = Vec::new();
    for c in &state.rig.channels {
        let mut row = view()
            .flex_row()
            .gap_2()
            .items_center()
            .child(text(c.name.clone()).w(px(90.)));
        for field in [
            ChannelField::GainDb,
            ChannelField::Pan,
            ChannelField::Mute,
            ChannelField::Solo,
        ] {
            let (name, range) = match field {
                ChannelField::GainDb => ("Gain", Some((-90., 12., 0.5))),
                ChannelField::Pan => ("Pan", Some((-1., 1., 0.05))),
                ChannelField::Mute => ("Mute", None),
                ChannelField::Solo => ("Solo", None),
            };
            row = row.child(control(
                s.clone(),
                &state,
                Field::Channel {
                    id: c.id.clone(),
                    field,
                },
                name,
                range,
            ));
        }
        if !state.running && c.kind == ChannelKind::Audio {
            let mut input = view()
                .flex_row()
                .gap_2()
                .child(crate::i18n::caption("Monitor"));
            for (label, inputs) in [
                ("Off", vec![]),
                ("In 1", vec![1]),
                ("In 2", vec![2]),
                ("In 1–2", vec![1, 2]),
            ] {
                let selected = state.rig.inputs.get(&c.id) == Some(&inputs);
                let s = s.clone();
                let channel = c.id.clone();
                let label = message(label);
                let label = if selected {
                    format!("✓ {label}")
                } else {
                    label
                };
                input = input.child(action(label, move || {
                    s.edit(vec![LiveEdit::Rig(RigEdit::SetHardwareInput {
                        channel: channel.clone(),
                        inputs: inputs.clone(),
                    })])
                }));
            }
            strips.push(view().gap_2().child(row).child(input).into_element());
        } else {
            strips.push(row.into_element());
        }
    }
    for send in &state.rig.sends {
        strips.push(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text(format!(
                    "{} → {}",
                    super::labels::channel(&state.rig, &send.source),
                    super::labels::channel(&state.rig, &send.destination)
                )))
                .child(control(
                    s.clone(),
                    &state,
                    Field::SendLevelDb {
                        id: send.id.clone(),
                    },
                    "Send dB",
                    Some((-90., 12., 0.5)),
                ))
                .child(control(
                    s.clone(),
                    &state,
                    Field::SendEnabled {
                        id: send.id.clone(),
                    },
                    "Enabled",
                    None,
                ))
                .into_element(),
        );
    }
    for plugin in &state.rig.plugins {
        strips.push(
            view()
                .flex_row()
                .gap_2()
                .child(text(plugin.locator.native_id.clone()))
                .child(control(
                    s.clone(),
                    &state,
                    Field::PluginEnabled {
                        id: plugin.id.clone(),
                    },
                    "Enabled",
                    None,
                ))
                .into_element(),
        );
    }
    let selected = signal(
        state
            .preview
            .iter()
            .map(|(f, _, owner)| CaptureSelection {
                field: f.clone(),
                destination: owner.clone(),
            })
            .collect::<Vec<_>>(),
    );
    let mut choices = Vec::new();
    for (field, value, owner) in state.preview {
        let target = super::labels::field(&state.rig, &field);
        let layer = state
            .layers
            .iter()
            .find(|l| l.id == owner)
            .map_or_else(|| owner.clone(), super::labels::layer);
        let name = format!(
            "{target} → {layer}   {}",
            match value {
                FieldValue::Scalar(n) => format!("{n:.2}"),
                FieldValue::State(e) =>
                    message("{count} state chunks").replace("{count}", &e.chunks.len().to_string()),
            }
        );
        choices.push(
            dynamic(move || {
                let field = field.clone();
                let owner = owner.clone();
                let checked = selected.get().iter().any(|s| s.field == field);
                action(
                    if checked {
                        format!("✓ {name}")
                    } else {
                        name.clone()
                    },
                    move || {
                        let mut fields = selected.get_untracked();
                        if checked {
                            fields.retain(|s| s.field != field)
                        } else {
                            fields.push(CaptureSelection {
                                field: field.clone(),
                                destination: owner.clone(),
                            })
                        }
                        selected.set(fields)
                    },
                )
            })
            .into_element(),
        );
    }
    if !choices.is_empty() {
        let s = s.clone();
        choices.push(
            action("Capture selected", move || {
                let fields = selected.get_untracked();
                if !fields.is_empty() {
                    s.capture(fields)
                }
            })
            .into_element(),
        );
    }
    view()
        .gap_2()
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text(format!("{title}{dirty} · {mode}")).text_lg())
                .child(file),
        )
        .child(view().flex_row().gap_2().child(layers))
        .child(view().flex_row().gap_2().child(performance))
        .child(choices)
        .child(slots)
        .child(parameters)
        .child(midi)
        .child(strips)
}
fn control(
    s: Rc<Session>,
    state: &State,
    field: Field,
    name: &'static str,
    range: Option<(f64, f64, f64)>,
) -> impl IntoElement {
    let Some(resolved) = state.rig.fields.get(&field) else {
        return view().into_element();
    };
    let FieldValue::Scalar(value) = resolved.value else {
        return view().into_element();
    };
    let mut row = view().flex_row().gap_2().items_center();
    if let Some((min, max, step)) = range {
        let n = signal(value);
        let set = s.clone();
        let f = field.clone();
        row = row
            .child(text(message(name)))
            .child(
                slider()
                    .w(px(85.))
                    .min(min)
                    .max(max)
                    .step(step)
                    .value(move || Some(SliderValue::Single(n.get())))
                    .track_class("h-2 rounded bg-slate-700")
                    .thumb_class("size-4 rounded bg-white")
                    .on_change(move |v: &SliderValue| {
                        if let SliderValue::Single(value) = v {
                            n.set(*value);
                        }
                    })
                    .on_change_end(move |v: &SliderValue| {
                        if let SliderValue::Single(value) = v {
                            set.set(f.clone(), Some(FieldValue::Scalar(*value)));
                        }
                    }),
            )
            .child(text(move || format!("{:.1}", n.get())));
    } else {
        let set = s.clone();
        let f = field.clone();
        row = row.child(action(
            if value != 0.0 {
                format!("✓ {}", message(name))
            } else {
                message(name)
            },
            move || {
                set.set(
                    f.clone(),
                    Some(FieldValue::Scalar(if value == 0.0 { 1.0 } else { 0.0 })),
                )
            },
        ));
    }
    if !state.running && state.layer != "project" && resolved.owner == state.layer {
        row = row.child(action("Inherit", move || s.set(field.clone(), None)));
    }
    row.into_element()
}
