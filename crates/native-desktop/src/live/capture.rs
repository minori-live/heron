use super::{
    Session,
    controls::{Sheet, Workspace, check},
    worker::State,
};
use crate::{
    app::dialog,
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
    let busy = s.busy;
    let mut choices_view = view().gap(px(16.)).child(
        caption("After capturing the values you want, retry switching Patch, returning to Edit or closing. Any remaining adjustments still need a decision.")
            .text_size(px(14.)).line_height(px(21.)).text_color(rgb(palette().muted))
    );
    let name = |id: &str| {
        state
            .layers
            .iter()
            .find(|layer| layer.id == id)
            .map(super::labels::layer)
            .unwrap_or_else(|| id.to_owned())
    };
    let is_patch = |id: &str| {
        state
            .layers
            .iter()
            .any(|layer| layer.id == id && layer.kind == "patch")
    };
    let mut groups = BTreeMap::new();
    for change in &state.preview {
        groups
            .entry(&change.owner)
            .or_insert_with(Vec::new)
            .push(change);
    }
    if state
        .preview
        .iter()
        .any(|change| matches!(change.field, Field::PluginState { .. }))
    {
        choices_view=choices_view.child(caption("Complete state includes parameter values inside the plug-in. Separately saved parameter overrides are applied afterwards; select their changes too if you want to keep them.")
            .text_size(px(14.)).line_height(px(21.)).text_color(rgb(palette().muted)));
    }
    if groups.is_empty() {
        choices_view = choices_view
            .child(caption("No capturable changes in this preview.").text_size(px(14.)));
    }
    for (owner, items) in groups {
        let owner_name = name(owner);
        let mut group = view().gap(px(8.)).child(
            text(message("Currently defined by {name}").replace("{name}", &owner_name))
                .text_size(px(14.))
                .font_weight(FontWeight::BOLD),
        );
        for change in items {
            let field = &change.field;
            let title = super::labels::field(&state.rig, field);
            let destination = signal(owner.clone());
            let value = if matches!(field, Field::PluginState { .. }) {
                format!(
                    "{} → {}",
                    message("Saved state"),
                    message("Frozen performance state")
                )
            } else {
                format!(
                    "{} → {}",
                    display_value(field, change.stored.as_ref()),
                    display_value(field, Some(&change.observed))
                )
            };
            let selected = field.clone();
            let target = field.clone();
            group = group.child(check(
                title.clone(),
                value,
                move || choices.with(|all| all.contains_key(&selected)),
                move |active| {
                    choices.update(|all| {
                        if active {
                            all.insert(target.clone(), destination.get_untracked());
                        } else {
                            all.remove(&target);
                        }
                    })
                },
            ));
            if matches!(field, Field::PluginState { .. }) {
                let mut options = vec![(
                    owner.clone(),
                    message("Current owner: {name}").replace("{name}", &owner_name),
                )];
                if is_patch(&state.layer) && &state.layer != owner {
                    options.push((
                        state.layer.clone(),
                        message("Only active Patch: {name}").replace("{name}", &name(&state.layer)),
                    ));
                }
                let scope = if owner == "project" {
                    message(
                        "Updates Project and every Set or Patch that inherits this plug-in state.",
                    )
                } else if is_patch(owner) {
                    patch_scope(&owner_name)
                } else {
                    message(
                        "Updates {name} and every Patch that inherits this state from that Set.",
                    )
                    .replace("{name}", &owner_name)
                };
                let patch = patch_scope(&name(&state.layer));
                let owner = owner.clone();
                let key = field.clone();
                group = group.child(dynamic(move || {
                    let current = destination.get();
                    let disabled = busy.get() || choices.with(|all| !all.contains_key(&key));
                    let target = key.clone();
                    view()
                        .pl(px(20.))
                        .gap(px(8.))
                        .child(caption("Save complete state to").text_size(px(12.)))
                        .child(
                            view()
                                .disabled(disabled)
                                .child(heron_native_ui::form_choice(
                                    message("Save destination for {name}")
                                        .replace("{name}", &title),
                                    options.clone(),
                                    current.clone(),
                                    move |value| {
                                        destination.set(value.clone());
                                        choices.update(|all| {
                                            if let Some(current) = all.get_mut(&target) {
                                                *current = value.clone();
                                            }
                                        })
                                    },
                                )),
                        )
                        .child(
                            text(if current == owner {
                                scope.clone()
                            } else {
                                patch.clone()
                            })
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(palette().muted)),
                        )
                }));
            }
        }
        choices_view = choices_view.child(group);
    }
    choices_view.child(
        dialog::actions()
            .child(
                dialog::secondary("Cancel", move || w.sheet.set(None)).disabled(move || busy.get()),
            )
            .child(dynamic(move || {
                let count = choices.with(BTreeMap::len);
                let s = s.clone();
                dialog::button_for(
                    message("Capture {count} selected").replace("{count}", &count.to_string()),
                    dialog::DialogTone::Primary,
                    move || {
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
                    },
                )
                .disabled(move || busy.get() || count == 0)
            })),
    )
}

fn patch_scope(name: &str) -> String {
    message("Creates or replaces the state in {name}. Other Patches keep their state.")
        .replace("{name}", name)
}

pub(super) fn leave(s: Rc<Session>, w: Workspace, switching: bool) -> impl IntoElement {
    let stop = s.clone();
    view().child(
        dialog::actions()
            .child(dialog::danger("Discard adjustments", move || {
                stop.run(move |s| async move {
                    if switching {
                        s.activate_after(w.switch_to.get_untracked(), true).await?;
                    } else {
                        s.stop(true).await?;
                    }
                    w.sheet.set(None);
                    Ok(())
                })
            }))
            .child(dialog::secondary("Cancel", move || w.sheet.set(None)))
            .child(dialog::primary("Capture…", move || {
                s.run(move |s| async move {
                    s.worker()?.with(|d| d.preview()).await?;
                    w.sheet.set(Some(Sheet::Capture));
                    Ok(())
                })
            })),
    )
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
                    format!("{n:.1} dB")
                }
            }
            Field::Channel {
                field: ChannelField::Mute | ChannelField::Solo,
                ..
            }
            | Field::SendEnabled { .. }
            | Field::PluginEnabled { .. } => message(if *n != 0. { "On" } else { "Off" }),
            _ => format!("{n:.4}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned(),
        },
    }
}
