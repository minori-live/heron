use super::{
    Session,
    controls::{Sheet, Workspace, entry, field, pill},
    worker::State,
};
use crate::{
    app::{action, dialog},
    i18n::{caption, message},
};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use heron_project_document::live::{FieldValue, LiveEdit, LiveLayer};
use nsh_base::button;
use nsh_core::prelude::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    NewSet,
    NewPatch,
    Rename,
    Copy,
    Delete,
}
impl Action {
    pub fn title(self) -> &'static str {
        match self {
            Self::NewSet => "New set",
            Self::NewPatch => "New patch",
            Self::Rename => "Rename",
            Self::Copy => "Duplicate",
            Self::Delete => "Delete",
        }
    }
}

pub(super) fn panel(s: Rc<Session>, state: &State, w: Workspace) -> impl IntoElement + use<> {
    let p = palette();
    let mut tree = view().w_full().p(px(8.));
    let add = |layer: &LiveLayer| {
        let id = layer.id.clone();
        let running = state.running;
        let is_active = running && state.layer == layer.id;
        let is_selected = if running {
            w.selected.get_untracked() == id
        } else {
            state.layer == id
        };
        let is_patch = layer.kind == "patch";
        let icon = match layer.kind.as_str() {
            "set" => Icon::Folder,
            "patch" => Icon::EighthNote,
            _ => Icon::FileHeadphone,
        };
        let name = if layer.kind == "project" {
            if state.rig.config.name == "Untitled" {
                message("Untitled Live")
            } else {
                state.rig.config.name.clone()
            }
        } else {
            layer.name.clone()
        };
        let tag = message(if is_active {
            "Active"
        } else if is_patch {
            "Patch"
        } else if layer.kind == "set" {
            "Set"
        } else {
            "Project"
        });
        let selected_id = id.clone();
        let marked = move || {
            if running {
                w.selected.get() == selected_id
            } else {
                is_selected
            }
        };
        let select = s.clone();
        let selected_ink = marked.clone();
        let tile = button()
            .flex_1()
            .min_w(px(0.))
            .h(px(32.))
            .px(px(8.))
            .rounded(px(6.))
            .flex_row()
            .items_center()
            .gap(px(8.))
            .bg(move || rgba(if marked() { (p.action << 8) | 0x29 } else { 0 }))
            .accessibility_label(name.clone())
            .on_press(move || {
                w.selected.set(id.clone());
                if !running {
                    select.select(id.clone())
                }
            })
            .child(dynamic(move || {
                glyph(icon, 14., if selected_ink() { p.action } else { p.subtle })
            }))
            .child(
                text(name)
                    .text_size(px(8.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1()
                    .truncate(),
            )
            .child(
                text(tag)
                    .text_size(px(7.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.action)),
            );
        let mut row = view()
            .w_full()
            .flex_row()
            .gap(px(4.))
            .items_center()
            .pl(px(if is_patch { 16. } else { 0. }))
            .child(tile);
        if running && layer.kind != "set" {
            let play = s.clone();
            let target = layer.id.clone();
            row = row.child(pill(message("Activate"), is_active, false, move || {
                if play.current().is_ok_and(|st| st.pending > 0) {
                    w.switch_to.set(target.clone());
                    w.sheet.set(Some(Sheet::Switch));
                } else {
                    let target = target.clone();
                    play.run(move |s| async move { s.activate(target).await });
                }
            }));
        }
        row
    };
    for project in state.layers.iter().filter(|l| l.kind == "project") {
        tree = tree.child(add(project));
    }
    for set in state.layers.iter().filter(|l| l.kind == "set") {
        tree = tree.child(add(set));
        for patch in state
            .layers
            .iter()
            .filter(|l| l.parent.as_ref() == Some(&set.id))
        {
            tree = tree.child(add(patch));
        }
    }
    let head = view()
        .h(px(43.))
        .px(px(16.))
        .justify_center()
        .flex_shrink_0()
        .border_b_1()
        .border_color(rgb(p.border))
        .child(
            text(message("Live document"))
                .text_size(px(12.))
                .text_color(rgb(p.muted)),
        );
    let mut footer = view()
        .p(px(12.))
        .gap(px(8.))
        .border_t_1()
        .border_color(rgb(p.border));
    if !state.running {
        let has_set = state.layers.iter().any(|l| l.kind == "set");
        footer = footer.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(8.))
                .child(pill(message("Add Set"), false, false, move || {
                    w.sheet.set(Some(Sheet::Layer(Action::NewSet)))
                }))
                .child(pill(message("Add Patch"), !has_set, false, move || {
                    w.sheet.set(Some(Sheet::Layer(Action::NewPatch)))
                })),
        );
        if state.layer != "project" {
            footer = footer.child(view().flex_row().flex_wrap().gap(px(8.)).child(
                [Action::Rename, Action::Copy, Action::Delete].map(|a| {
                    pill(message(a.title()), false, false, move || {
                        w.sheet.set(Some(Sheet::Layer(a)))
                    })
                    .into_element()
                }),
            ));
        }
        let current = state
            .layers
            .iter()
            .find(|l| l.id == state.layer)
            .map(super::labels::layer)
            .unwrap_or_default();
        footer = footer.child(
            text(crate::i18n::formatted(
                "Editing: {name}",
                &[("name", current)],
            ))
            .text_size(px(12.))
            .text_color(rgb(p.muted)),
        );
        if state.layer != "project" {
            let select = s.clone();
            footer=footer.child(caption("Channels, routing and plug-in chains belong to Project. Select Project to change their structure.").text_xs().text_color(rgb(p.muted)))
                .child(pill(message("Go to Project"),false,false,move||{w.selected.set("project".into());select.select("project".into());}));
        }
        footer = footer.child(fields(s, state, w, false)).child(pill(
            message("Field overrides…"),
            false,
            false,
            move || w.sheet.set(Some(Sheet::Fields)),
        ));
    } else {
        footer=footer.child(caption("Select a row to browse. Activate Project or a Patch to change the sound. Mixer controls always adjust the active performance.").text_xs().text_color(rgb(p.muted)));
    }
    footer = footer.child(
        button()
            .w_full()
            .h(px(25.))
            .px(px(12.))
            .items_center()
            .flex_row()
            .gap(px(8.))
            .bg(rgba(0))
            .disabled(state.running)
            .accessibility_label(message("Audio & MIDI devices"))
            .on_press(move || w.sheet.set(Some(Sheet::Devices)))
            .child(glyph(Icon::Settings2, 14., p.muted))
            .child(
                text(message("Audio & MIDI devices"))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.muted)),
            ),
    );
    view()
        .w_full()
        .h_full()
        .bg(rgb(p.sunken))
        .border_r_1()
        .border_color(rgb(p.border))
        .child(head)
        .child(scroll().flex_1().child(tree))
        .child(
            scroll()
                .max_h(move || px(((window().height.0 - 117.) * 0.65).max(80.)))
                .child(footer),
        )
}

pub(super) fn fields(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
    edit: bool,
) -> impl IntoElement + use<> {
    use heron_project_document::live::Field;
    let rig = state.rig.clone();
    let layers = state.layers.clone();
    let layer = state.layer.clone();
    let p = palette();
    dynamic(move || {
        let channel = w.channel.get();
        let channel_name = super::labels::channel(&rig, &channel);
        let can_override = edit && layer != "project";
        let mut rows = if edit {
            view().child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        text(channel_name.to_owned())
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(13.)),
                    )
                    .child(
                        caption("Fields defined by")
                            .w(px(120.))
                            .text_size(px(12.))
                            .text_color(rgb(p.muted)),
                    )
                    .child(can_override.then(|| view().w(px(116.)))),
            )
        } else {
            view()
                .pt(px(12.))
                .border_t_1()
                .border_color(rgb(p.border))
                .child(text(format!("{} · {}", channel_name, message("Fields defined by"))).text_xs().text_color(rgb(p.muted)))
                .child(view().my(px(8.)).child(caption("Edits affect the defining layer and every Set or Patch that inherits that field.").text_size(px(11.)).line_height(px(12.)).text_color(rgb(p.muted))))
        };
        for (field, resolved) in &rig.fields {
            let (belongs, label) = match field {
                Field::Channel { id, field: f } => (
                    id == &channel,
                    message(match f {
                        heron_project_document::live::ChannelField::GainDb => "Gain",
                        heron_project_document::live::ChannelField::Pan => "Pan",
                        heron_project_document::live::ChannelField::Mute => "Mute",
                        heron_project_document::live::ChannelField::Solo => "Solo",
                    }),
                ),
                Field::PluginParameter { id, .. }
                | Field::PluginEnabled { id }
                | Field::PluginState { id } => (
                    edit && rig
                        .plugins
                        .iter()
                        .any(|p| p.channel == channel && &p.id == id),
                    super::labels::field(&rig, field),
                ),
                Field::SendLevelDb { id } | Field::SendEnabled { id } => (
                    edit && rig.sends.iter().any(|s| s.source == channel && &s.id == id),
                    super::labels::field(&rig, field),
                ),
            };
            if !belongs {
                continue;
            }
            let owner = layers
                .iter()
                .find(|x| x.id == resolved.owner)
                .map(super::labels::layer)
                .unwrap_or_else(|| resolved.owner.clone());
            let mut row = view()
                .flex_row()
                .gap(px(if edit { 12. } else { 4. }))
                .items_center()
                .when(edit, |v| v.min_h(px(if can_override { 40. } else { 32. })))
                .child(
                    text(label)
                        .text_size(px(if edit { 13. } else { 11. }))
                        .line_height(px(if edit { 18. } else { 12. }))
                        .flex_1()
                        .truncate(),
                )
                .child(
                    text(owner)
                        .text_size(px(if edit { 12. } else { 11. }))
                        .line_height(px(if edit { 18. } else { 12. }))
                        .when(edit, |v| v.w(px(120.)).truncate().text_color(rgb(p.muted))),
                );
            if can_override {
                let session = s.clone();
                let field = field.clone();
                let layer = layer.clone();
                let local = layer == resolved.owner;
                let value = (!local).then(|| resolved.value.clone());
                row = row.child(view().w(px(116.)).child(action(
                    if local { "Revert" } else { "Override here" },
                    move || {
                        session.edit(vec![LiveEdit::SetField {
                            field: field.clone(),
                            layer: layer.clone(),
                            value: value.clone(),
                        }])
                    },
                )));
            }
            rows = rows.child(row);
        }
        if can_override {
            for plug in rig.plugins.iter().filter(|pl| pl.channel == channel) {
                let field = Field::PluginState {
                    id: plug.id.clone(),
                };
                if !rig.fields.contains_key(&field) {
                    let value =
                        FieldValue::State(heron_dsp_runtime::protocol::PluginStateEnvelope {
                            version: 1,
                            chunks: vec![],
                        });
                    let sess = s.clone();
                    let layer = layer.clone();
                    rows = rows.child(action(
                        format!(
                            "{} · {}",
                            plug.locator.native_id,
                            message("Override plug-in state here")
                        ),
                        move || {
                            sess.edit(vec![LiveEdit::SetField {
                                layer: layer.clone(),
                                field: field.clone(),
                                value: Some(value.clone()),
                            }])
                        },
                    ));
                }
            }
        }
        rows
    })
}

pub(super) fn edit_form(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
    kind: Action,
) -> impl IntoElement + use<> {
    let local = state.layers.iter().find(|l| l.id == state.layer).cloned();
    let name = signal(match kind {
        Action::Rename => local.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
        Action::Copy => format!(
            "{} {}",
            local.as_ref().map(|l| l.name.as_str()).unwrap_or(""),
            message("copy")
        ),
        _ => String::new(),
    });
    let sets: Vec<_> = state
        .layers
        .iter()
        .filter(|l| l.kind == "set")
        .cloned()
        .collect();
    let parent = signal(
        local
            .as_ref()
            .and_then(|l| match l.kind.as_str() {
                "set" => Some(l.id.clone()),
                "patch" => l.parent.clone(),
                _ => None,
            })
            .or_else(|| sets.first().map(|l| l.id.clone()))
            .unwrap_or_default(),
    );
    let mut form = view().gap(px(12.));
    let layers = state.layers.clone();
    let existing = local.clone();
    let commit = Rc::new(move || {
        let id = s.operation();
        let name = name.get_untracked().trim().to_owned();
        let parent = parent.get_untracked();
        let old = existing.clone();
        if kind != Action::Delete && name.is_empty() {
            return;
        }
        let (edit, selected) = match kind {
            Action::NewSet => (
                LiveEdit::AddSet {
                    id: id.clone(),
                    name,
                },
                id,
            ),
            Action::NewPatch => (
                LiveEdit::AddPatch {
                    id: id.clone(),
                    name,
                    set: parent,
                },
                id,
            ),
            Action::Rename => {
                let Some(l) = old else { return };
                (
                    LiveEdit::RenameLayer {
                        id: l.id.clone(),
                        name,
                    },
                    l.id,
                )
            }
            Action::Copy => {
                let Some(l) = old else { return };
                let patches = layers
                    .iter()
                    .filter(|p| p.parent.as_ref() == Some(&l.id))
                    .map(|p| (p.id.clone(), s.operation()))
                    .collect();
                (
                    LiveEdit::CopyLayer {
                        source: l.id,
                        id: id.clone(),
                        name,
                        parent: if l.kind == "set" {
                            "project".into()
                        } else {
                            parent
                        },
                        patches,
                    },
                    id,
                )
            }
            Action::Delete => {
                let Some(l) = old else { return };
                (
                    LiveEdit::DeleteLayer { id: l.id },
                    l.parent.unwrap_or_else(|| "project".into()),
                )
            }
        };
        s.run(move |s| async move {
            let revision = s.current()?.rig.revision;
            let operation = s.operation();
            let layer = selected.clone();
            s.worker()?
                .with(move |d| {
                    d.edit(revision, &operation, &[edit])?;
                    d.layer = layer;
                    Ok(())
                })
                .await?;
            w.selected.set(selected);
            w.sheet.set(None);
            Ok(())
        })
    });
    if kind == Action::Delete {
        if let Some(layer) = &local {
            let patches = state
                .layers
                .iter()
                .filter(|p| p.parent.as_deref() == Some(&layer.id))
                .collect::<Vec<_>>();
            let count = state.overrides.get(&layer.id).copied().unwrap_or_default()
                + patches
                    .iter()
                    .filter_map(|p| state.overrides.get(&p.id))
                    .sum::<u64>();
            form = form
                .child(
                    text(layer.name.clone())
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(crate::i18n::formatted(
                        "{patches} child patches · {count} local field overrides",
                        &[
                            ("patches", patches.len().to_string()),
                            ("count", count.to_string()),
                        ],
                    ))
                    .text_size(px(12.))
                    .text_color(rgb(palette().muted)),
                );
        }
    } else {
        let submit = commit.clone();
        form = form.child(field(
            "Name",
            entry("Name", name, w)
                .auto_focus(true)
                .select_text_on_focus(true)
                .on_submit(move |_: &str| submit()),
        ));
    }
    if kind == Action::NewPatch
        || kind == Action::Copy && local.as_ref().is_some_and(|l| l.kind == "patch")
    {
        form = form.child(field(
            "Destination set",
            dynamic(move || {
                heron_native_ui::choice(
                    message("Destination set"),
                    sets.iter()
                        .map(|set| (set.id.clone(), set.name.clone()))
                        .collect(),
                    parent.get(),
                    move |id| parent.set(id),
                )
            }),
        ));
    }
    let confirm = if kind == Action::Delete {
        dialog::danger(kind.title(), move || commit())
    } else {
        dialog::primary(kind.title(), move || commit())
            .disabled(move || name.with(|name| name.trim().is_empty()))
    };
    form.child(
        dialog::actions()
            .child(dialog::secondary("Cancel", move || w.sheet.set(None)))
            .child(confirm),
    )
}
