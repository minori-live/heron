use super::{
    Session,
    controls::{Sheet, Workspace, entry, pill},
    worker::State,
};
use crate::{
    app::dialog,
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
    RenameShow,
    NewSet,
    NewPatch,
    Rename,
    Copy,
    Delete,
}
impl Action {
    pub fn title(self) -> &'static str {
        match self {
            Self::NewSet => "Add Set",
            Self::NewPatch => "Add Patch",
            Self::Rename | Self::RenameShow => "Rename",
            Self::Copy => "Copy",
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
                    .text_size(px(6.))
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
                let target = target.clone();
                play.run(move |s| async move {
                    s.finish_editor().await?;
                    if s.current()?.pending > 0 {
                        w.switch_to.set(target);
                        w.sheet.set(Some(Sheet::Switch));
                        Ok(())
                    } else {
                        s.activate(target).await
                    }
                });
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
            .line_height(px(12.))
            .text_color(rgb(p.muted)),
        );
        if state.layer != "project" {
            let select = s.clone();
            footer=footer.child(caption("Channels, routing and plug-in chains belong to Project. Select Project to change their structure.").text_size(px(12.)).line_height(px(12.)).text_color(rgb(p.muted)))
                .child(pill(message("Go to Project"),false,false,move||{w.selected.set("project".into());select.select("project".into());}));
        }
        footer = footer.child(fields(s.clone(), state, w, false)).child(pill(
            message("Field overrides…"),
            false,
            false,
            move || {
                s.run(move |s| async move {
                    s.finish_editor().await?;
                    w.sheet.set(Some(Sheet::Fields));
                    Ok(())
                });
            },
        ));
    } else {
        footer=footer.child(caption("Select a row to browse. Activate Project or a Patch to change the sound. Mixer controls always adjust the active performance.").text_size(px(12.)).line_height(px(12.)).text_color(rgb(p.muted)));
    }
    footer = footer.child(
        button()
            .w_full()
            .min_h(px(24.))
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
    use super::labels;
    use heron_project_document::live::{ChannelField, Field};
    let rig = state.rig.clone();
    let layers = state.layers.clone();
    let layer = state.layer.clone();
    let p = palette();
    dynamic(move || {
        let channel = w.channel.get();
        let channel_name = labels::channel(&rig, &channel);
        let owner_name = |id: &str| {
            layers
                .iter()
                .find(|x| x.id == id)
                .map(labels::layer)
                .unwrap_or_else(|| id.to_owned())
        };
        let plugins = rig.plugins.iter().filter(|pl| pl.channel == channel);
        let mut entries = Vec::new();
        for (name, field) in [
            ("Gain", ChannelField::GainDb),
            ("Pan", ChannelField::Pan),
            ("Mute", ChannelField::Mute),
            ("Solo", ChannelField::Solo),
        ] {
            entries.push((
                message(name),
                Field::Channel {
                    id: channel.clone(),
                    field,
                },
            ));
        }
        for send in rig.sends.iter().filter(|send| send.source == channel) {
            for (label, field) in [
                (
                    "Level",
                    Field::SendLevelDb {
                        id: send.id.clone(),
                    },
                ),
                (
                    "Enabled",
                    Field::SendEnabled {
                        id: send.id.clone(),
                    },
                ),
            ] {
                entries.push((
                    crate::i18n::formatted(
                        "Send to {target} · {field}",
                        &[
                            (
                                "target",
                                labels::channel(&rig, &send.destination).to_owned(),
                            ),
                            ("field", message(label)),
                        ],
                    ),
                    field,
                ));
            }
        }
        let mut has_plugins = false;
        for plugin in plugins {
            has_plugins = true;
            let name = &plugin.locator.native_id;
            entries.push((
                format!("{name} · {}", message("Enabled")),
                Field::PluginEnabled {
                    id: plugin.id.clone(),
                },
            ));
            entries.push((
                format!("{name} · {}", message("Complete plug-in state")),
                Field::PluginState {
                    id: plugin.id.clone(),
                },
            ));
            for field in rig.fields.keys() {
                if let Field::PluginParameter { id, key } = field
                    && id == &plugin.id
                {
                    entries.push((format!("{name} · {key}"), field.clone()));
                }
            }
        }
        let mut content = view();
        if edit {
            content = content.gap(px(16.)).child(
                text(format!("{channel_name} · {}", owner_name(&layer)))
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::MEDIUM),
            );
            for (show, copy) in [
                (
                    layer == "project",
                    "Project values are shared by all Sets and Patches that inherit them. Select a Set or Patch to create an override.",
                ),
                (
                    has_plugins,
                    "Override here copies the complete saved plug-in state, including embedded parameter values. Revert restores the inherited state. Separately saved parameter overrides are applied after the complete state.",
                ),
            ] {
                if show {
                    content = content.child(
                        caption(copy)
                            .text_size(px(14.))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted)),
                    );
                }
            }
        } else {
            content=content.pt(px(12.)).border_t_1().border_color(rgb(p.border))
                .child(text(format!("{channel_name} · {}",message("Fields defined by"))).truncate().text_size(px(12.)).line_height(px(12.)).text_color(rgb(p.muted)))
                .child(view().my(px(8.)).child(caption("Edits affect the defining layer and every Set or Patch that inherits that field.")
                    .text_size(px(12.)).line_height(px(12.)).text_color(rgb(p.muted))));
        }
        // Share the table proportions between headings and rows. The defining
        // layer and override action need more room than a numeric value.
        let column = |weight: f32| view().min_w(px(0.)).flex_1().flex_grow(weight);
        let [field_width, value_width, owner_width, action_width] = [18.25, 15.5, 39., 27.25];
        let mut rows = view();
        if edit {
            let heading = |label| {
                caption(label)
                    .text_size(px(14.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.subtle))
            };
            rows = rows.px(px(3.)).child(
                view()
                    .flex_row()
                    .gap(px(12.))
                    .items_center()
                    .child(column(field_width).child(heading("Field")))
                    .child(column(value_width).child(heading("Value")))
                    .child(column(owner_width).child(heading("Defining layer")))
                    .child(column(action_width).child(heading("Override"))),
            );
        }
        for (label, field) in entries {
            let resolved = rig.fields.get(&field);
            if resolved.is_none() && !matches!(field, Field::PluginState { .. }) {
                continue;
            }
            let owner = resolved.map_or("project", |r| r.owner.as_str());
            let name = owner_name(owner);
            let mut row = view()
                .flex_row()
                .items_center()
                .gap(px(if edit { 12. } else { 8. }));
            if !edit {
                rows = rows.child(
                    row.child(
                        text(label)
                            .flex_1()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(12.)),
                    )
                    .child(
                        text(name)
                            .flex_1()
                            .truncate()
                            .text_right()
                            .text_size(px(12.))
                            .line_height(px(12.)),
                    ),
                );
                continue;
            }
            let value = match resolved.map(|r| &r.value) {
                Some(FieldValue::State(state))
                    if state
                        .chunks
                        .iter()
                        .any(|chunk| !chunk.bytes.bytes.is_empty()) =>
                {
                    message("Stored plug-in state")
                }
                _ if matches!(field, Field::PluginState { .. }) => message("Plug-in default state"),
                Some(FieldValue::Scalar(n))
                    if matches!(
                        field,
                        Field::Channel {
                            field: ChannelField::Mute | ChannelField::Solo,
                            ..
                        } | Field::PluginEnabled { .. }
                            | Field::SendEnabled { .. }
                    ) =>
                {
                    message(if *n == 0. { "Off" } else { "On" })
                }
                Some(FieldValue::Scalar(n)) => n.to_string(),
                _ => "—".into(),
            };
            row = row.min_h(px(32.)).py(px(4.)).child(
                [
                    (field_width, label),
                    (value_width, value),
                    (owner_width, name),
                ]
                .map(|(width, item)| {
                    column(width)
                        .child(
                            text(item)
                                .text_size(px(14.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .into_element()
                }),
            );
            let mut cell = column(action_width).items_start();
            if layer == "project" {
                cell = cell.child(text("—").text_size(px(14.)).line_height(px(16.)));
            } else {
                let session = s.clone();
                let local = layer == owner;
                let layer = layer.clone();
                let value = (!local).then(|| {
                    resolved.map_or_else(
                        || {
                            FieldValue::State(heron_dsp_runtime::protocol::PluginStateEnvelope {
                                version: 1,
                                chunks: vec![],
                            })
                        },
                        |r| r.value.clone(),
                    )
                });
                cell = cell.child(pill(
                    message(if local {
                        "Revert to parent"
                    } else {
                        "Override here"
                    }),
                    false,
                    false,
                    move || {
                        session.edit(vec![LiveEdit::SetField {
                            field: field.clone(),
                            layer: layer.clone(),
                            value: value.clone(),
                        }]);
                    },
                ));
            }
            rows = rows.child(row.child(cell));
        }
        if edit {
            content.child(rows)
        } else {
            content.child(scroll().max_h(px(160.)).child(rows))
        }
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
        Action::RenameShow => state.rig.config.name.clone(),
        Action::Rename => local.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
        Action::Copy => {
            message("{name} copy").replace("{name}", local.as_ref().map_or("", |l| l.name.as_str()))
        }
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
    let mut form = view().gap(px(16.)).pr(px(15.));
    let needs_destination = kind == Action::NewPatch
        || kind == Action::Copy && local.as_ref().is_some_and(|l| l.kind == "patch");
    let busy = s.busy;
    let layers = state.layers.clone();
    let existing = local.clone();
    let commit = Rc::new(move || {
        let id = s.operation();
        let name = name.get_untracked().trim().to_owned();
        let parent = parent.get_untracked();
        let old = existing.clone();
        if busy.get_untracked()
            || (kind != Action::Delete && name.is_empty())
            || (needs_destination && parent.is_empty())
        {
            return;
        }
        let (edit, selected) = match kind {
            Action::RenameShow => {
                let Ok(current) = s.current() else { return };
                let mut config = current.rig.config;
                config.name = name;
                (
                    LiveEdit::Rig(heron_project_document::live::RigEdit::Configure(config)),
                    current.layer,
                )
            }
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
            s.finish_editor().await?;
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
            form = form.child(
                text(crate::i18n::formatted(
                    "Delete “{name}”, its {patches} Patches and {overrides} overrides?",
                    &[
                        ("name", layer.name.clone()),
                        ("patches", patches.len().to_string()),
                        ("overrides", count.to_string()),
                    ],
                ))
                .text_size(px(16.))
                .line_height(px(24.)),
            );
            if !patches.is_empty() {
                form = form.child(
                    view().pl(px(20.)).child(
                        patches
                            .into_iter()
                            .map(|patch| {
                                text(format!("• {}", patch.name))
                                    .text_size(px(14.))
                                    .line_height(px(21.))
                            })
                            .collect::<Vec<_>>(),
                    ),
                );
            }
            form = form.child(
                caption("Project values remain available. You can undo this deletion.")
                    .text_size(px(16.))
                    .line_height(px(24.)),
            );
        }
    } else {
        let submit = commit.clone();
        form = form.child(layer_field(
            "Name",
            entry("Name", name, w)
                .bg(|| rgb(palette().raised))
                .focus(|style| {
                    style
                        .border_color(rgb(palette().focus))
                        .outline(px(3.))
                        .outline_color(rgba((palette().focus << 8) | 0x52))
                })
                .max_length(200u32)
                .auto_focus(true)
                .select_text_on_focus(true)
                .on_submit(move |_: &str| submit()),
        ));
    }
    if needs_destination {
        form = form.child(layer_field(
            "Destination Set",
            dynamic(move || {
                heron_native_ui::form_choice(
                    message("Destination Set"),
                    sets.iter()
                        .map(|set| (set.id.clone(), set.name.clone()))
                        .collect(),
                    parent.get(),
                    move |id| parent.set(id),
                )
            }),
        ));
        if kind == Action::Copy
            && let Some(from) = local.and_then(|l| l.parent)
        {
            form=form.child(when(move || parent.with(|to| *to != from),|| {
                caption("The copied Patch will inherit its destination Set. Only explicit Patch overrides are copied.")
                    .text_size(px(14.)).line_height(px(21.)).text_color(rgb(palette().muted))
            }));
        }
    }
    let confirm = layer_button(kind.title(), move || commit()).disabled(move || {
        busy.get()
            || (kind != Action::Delete && name.with(|name| name.trim().is_empty()))
            || (needs_destination && parent.with(String::is_empty))
    });
    form.child(
        dialog::actions()
            .gap(px(8.))
            .child(layer_button("Cancel", move || w.sheet.set(None)).disabled(move || busy.get()))
            .child(confirm),
    )
}

fn layer_field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(8.))
        .child(caption(label).text_size(px(16.)).line_height(px(24.)))
        .child(control)
}

fn layer_button(label: &'static str, press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    dialog::secondary(label, press)
        .bg(|| rgb(palette().raised))
        .border_color(|| rgb(palette().border))
}
