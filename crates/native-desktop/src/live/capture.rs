use super::{
    Session,
    controls::{Sheet, Workspace},
    worker::State,
};
use crate::{
    app::action,
    i18n::{caption, message},
};
use heron_native_ui::palette;
use heron_project_document::live::{CaptureSelection, ChannelField, Field, FieldValue};
use nsh_core::prelude::*;
use std::{collections::BTreeMap, rc::Rc};

pub(super) fn sheet(s: Rc<Session>, state: &State, w: Workspace) -> impl IntoElement + use<> {
    let choices = signal(
        state
            .preview
            .iter()
            .map(|row| (row.field.clone(), row.owner.clone()))
            .collect::<BTreeMap<_, _>>(),
    );
    let mut choices_view = view().gap_2();
    for change in &state.preview {
        let (field, owner) = (&change.field, &change.owner);
        let target = super::labels::field(&state.rig, field);
        let field = field.clone();
        let owner = owner.clone();
        let layer = state.layer.clone();
        let is_patch = state
            .layers
            .iter()
            .any(|l| l.id == layer && l.kind == "patch");
        let old = display_value(&field, change.stored.as_ref());
        let value = format!(
            "{} → {}",
            old,
            display_value(&field, Some(&change.observed))
        );
        let names = state.layers.clone();
        choices_view = choices_view.child(dynamic(move || {
            let active = choices.with(|v| v.get(&field).cloned());
            let f = field.clone();
            let origin = owner.clone();
            let checked = active.is_some();
            let mut row = view()
                .flex_row()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(rgb(palette().border))
                .child(action(
                    format!("{} {target}", if checked { "☑" } else { "☐" }),
                    move || {
                        choices.update(|xs| {
                            if checked {
                                xs.remove(&f);
                            } else {
                                xs.insert(f.clone(), origin.clone());
                            }
                        })
                    },
                ))
                .child(text(value.clone()).text_xs());
            if let Some(current) = active {
                let label = names
                    .iter()
                    .find(|l| l.id == current)
                    .map(super::labels::layer)
                    .unwrap_or(current.clone());
                if matches!(field, Field::PluginState { .. }) && is_patch && layer != owner {
                    let new = if current == layer {
                        owner.clone()
                    } else {
                        layer.clone()
                    };
                    let f = field.clone();
                    row = row.child(action(label, move || {
                        choices.update(|xs| {
                            xs.insert(f.clone(), new.clone());
                        })
                    }));
                } else {
                    row = row.child(text(label).text_xs().text_color(rgb(palette().muted)));
                }
            }
            row
        }));
    }
    if state.preview.is_empty() {
        choices_view = choices_view.child(caption("No uncaptured changes"));
    }
    choices_view.child(action("Capture selected", move || {
        let selection = choices
            .get_untracked()
            .into_iter()
            .map(|(field, destination)| CaptureSelection { field, destination })
            .collect::<Vec<_>>();
        if selection.is_empty() {
            return;
        }
        s.run(move |s| async move {
            let op = s.operation();
            s.worker()?.with(move |d| d.capture(selection, op)).await?;
            w.sheet.set(None);
            Ok(())
        });
    }))
}

pub(super) fn leave(s: Rc<Session>, w: Workspace, switching: bool) -> impl IntoElement {
    let stop = s.clone();
    view()
        .gap_2()
        .child(caption("This performance has uncaptured changes"))
        .child(action("Preview capture", move || {
            s.run(move |s| async move {
                s.worker()?.with(|d| d.preview()).await?;
                w.sheet.set(Some(Sheet::Capture));
                Ok(())
            })
        }))
        .child(action(
            if switching {
                "Discard and activate"
            } else {
                "Discard and leave Perform"
            },
            move || {
                stop.run(move |s| async move {
                    if switching {
                        s.activate_after(w.switch_to.get_untracked(), true).await?;
                    } else {
                        s.stop(true).await?;
                    }
                    w.sheet.set(None);
                    Ok(())
                })
            },
        ))
        .child(action("Cancel", move || w.sheet.set(None)))
}

fn display_value(field: &Field, value: Option<&FieldValue>) -> String {
    match value {
        None => message("Not stored"),
        Some(FieldValue::State(state)) => crate::i18n::formatted(
            "{count} state chunks",
            &[("count", state.chunks.len().to_string())],
        ),
        Some(FieldValue::Scalar(n)) => match field {
            Field::Channel {
                field: ChannelField::GainDb,
                ..
            }
            | Field::SendLevelDb { .. } => {
                if *n <= -90. {
                    "−∞ dB".into()
                } else {
                    format!("{n:+.1} dB")
                }
            }
            Field::Channel {
                field: ChannelField::Mute | ChannelField::Solo,
                ..
            }
            | Field::SendEnabled { .. }
            | Field::PluginEnabled { .. } => message(if *n != 0. { "On" } else { "Off" }),
            _ => format!("{n:.3}"),
        },
    }
}
