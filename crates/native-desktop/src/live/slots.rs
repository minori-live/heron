use super::{Session, worker::State};
use crate::{
    app::{action, dialog},
    i18n::message,
    plugin_instance::{self, Choice},
};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_native_ui::palette;
use heron_project_document::live::*;
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) fn rack(s: Rc<Session>, state: &State, selected: String) -> impl IntoElement + use<> {
    let mut rows = Vec::new();
    if !state.running && state.layer == "project" {
        for c in state
            .rig
            .channels
            .iter()
            .filter(|c| c.id == selected && c.kind != ChannelKind::Master)
        {
            let channel = c.id.clone();
            let slot = state
                .rig
                .plugins
                .iter()
                .filter(|p| p.channel == c.id && !p.instrument)
                .map(|p| p.slot)
                .max()
                .map_or(0, |n| n.saturating_add(1));
            let options = signal(None::<Vec<Choice>>);
            let replace = signal(None::<Choice>);
            let existing = state
                .rig
                .plugins
                .iter()
                .find(|p| p.instrument && p.channel == channel)
                .map(|p| p.id.clone());
            let mut row = view()
                .app_class("flex-wrap")
                .flex_row()
                .gap_2()
                .items_center()
                .child(
                    text(c.name.clone())
                        .min_w(px(90.))
                        .flex_1()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                );
            for (label, bundled) in [("Add bundled plug-in", true), ("Browse plug-in", false)] {
                let scan = s.clone();
                row = row.child(dialog::secondary(label, move || {
                    scan.run(move |_| async move {
                        if let Some(choices) = if bundled {
                            Some(plugin_instance::bundled().await?)
                        } else {
                            plugin_instance::choices().await?
                        } {
                            options.set(Some(choices))
                        }
                        Ok(())
                    })
                }));
            }
            let is_instrument = c.kind == ChannelKind::Instrument;
            let select = s.clone();
            let append = std::rc::Rc::new(move |class: Choice| {
                let mut locator = class.locator;
                if let Some(key) = class.builtin {
                    locator.artifact_path = format!("builtin:{key}");
                }
                let id = select.operation();
                let mut edits = Vec::new();
                if class.instrument {
                    if let Some(prior) = &existing {
                        edits.push(LiveEdit::RemovePlugin { id: prior.clone() });
                    }
                    edits.push(LiveEdit::AddInstrument {
                        id: id.clone(),
                        channel: channel.clone(),
                        locator,
                    });
                } else {
                    edits.push(LiveEdit::AddPlugin {
                        id: id.clone(),
                        channel: channel.clone(),
                        slot,
                        locator,
                    });
                }
                if !class.audio.is_default() {
                    edits.push(LiveEdit::ConfigurePlugin {
                        id,
                        audio: class.audio,
                    });
                }
                select.edit(edits);
            });
            let replacing = state
                .rig
                .plugins
                .iter()
                .any(|plugin| plugin.instrument && plugin.channel == selected);
            let stage = append.clone();
            rows.push(
                view()
                    .gap(px(12.))
                    .child(row)
                    .child(dynamic(move || {
                        options.get().map(|classes| {
                            let mut list = Vec::new();
                            for class in classes {
                                let instrument = class.instrument;
                                if instrument && !is_instrument {
                                    continue;
                                }
                                let append = stage.clone();
                                list.push(
                                    action(class.name.clone(), move || {
                                        options.set(None);
                                        if instrument && replacing {
                                            replace.set(Some(class.clone()));
                                        } else {
                                            append(class.clone());
                                        }
                                    })
                                    .into_element(),
                                );
                            }
                            view().gap(px(6.)).child(list).child(
                                dialog::actions()
                                    .child(dialog::secondary("Cancel", move || options.set(None))),
                            )
                        })
                    }))
                    .child(dynamic(move || {
                        let class = replace.get()?;
                        let append = append.clone();
                        Some(
                            view()
                                .gap_2()
                                .child(
                                    text(message("Replace the current instrument?"))
                                        .text_size(px(13.)),
                                )
                                .child(
                                    dialog::actions()
                                        .child(dialog::secondary("Cancel", move || {
                                            replace.set(None)
                                        }))
                                        .child(dialog::danger("Replace instrument", move || {
                                            replace.set(None);
                                            append(class.clone());
                                        })),
                                ),
                        )
                    }))
                    .into_element(),
            );
        }
        let sources = crate::plugin_routing::Sources::live(&state.rig);
        for p in state.rig.plugins.iter().filter(|p| p.channel == selected) {
            let id = p.id.clone();
            let edit = s.clone();
            let controls = crate::plugin_routing::panel(
                s.tasks,
                crate::plugin_routing::Slot {
                    locator: p.locator.clone(),
                    builtin: None,
                    instrument: p.instrument,
                    audio: p.audio.clone(),
                },
                sources.for_channel(&p.channel),
                move |audio| {
                    edit.edit(vec![LiveEdit::ConfigurePlugin {
                        id: id.clone(),
                        audio,
                    }])
                },
            );
            let edit = s.clone();
            let id = p.id.clone();
            let mut menu = view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .child(action("Remove plug-in", move || {
                    edit.edit(vec![LiveEdit::RemovePlugin { id: id.clone() }])
                }));
            if !p.instrument {
                let mut effects: Vec<_> = state
                    .rig
                    .plugins
                    .iter()
                    .filter(|pl| pl.channel == selected && !pl.instrument)
                    .collect();
                effects.sort_by_key(|pl| pl.slot);
                if let Some(i) = effects.iter().position(|pl| pl.id == p.id) {
                    for (label, index) in [
                        ("Move up", i.checked_sub(1)),
                        ("Move down", i.checked_add(1)),
                    ] {
                        if let Some(peer) = index.and_then(|i| effects.get(i)) {
                            let id = p.id.clone();
                            let other = peer.id.clone();
                            let edit = s.clone();
                            menu = menu.child(action(label, move || {
                                edit.edit(vec![LiveEdit::MovePlugin {
                                    id: id.clone(),
                                    other: other.clone(),
                                }])
                            }));
                        }
                    }
                }
            }
            rows.push(
                view()
                    .gap_2()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(rgb(palette().border))
                    .child(
                        text(p.locator.native_id.clone())
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(menu)
                    .child(controls)
                    .into_element(),
            );
        }
    } else if state.running {
        for plugin in state.rig.plugins.iter().filter(|p| p.channel == selected) {
            let s = s.clone();
            let id = plugin.id.clone();
            rows.push(
                action(
                    message("Read {plugin} state for capture")
                        .replace("{plugin}", &plugin.locator.native_id),
                    move || {
                        let id = id.clone();
                        s.run(move |s| async move {
                            let instance = s
                                .active_ids
                                .borrow()
                                .get(&id)
                                .cloned()
                                .ok_or("Plug-in is inactive")?;
                            let ControlResult::PluginState { state } = s
                                .audio
                                .request(ControlCommand::SavePluginState {
                                    instance_id: instance,
                                })
                                .await?
                            else {
                                return Err("Unable to read native plug-in state".into());
                            };
                            s.worker()?
                                .with(move |d| {
                                    d.observe(Field::PluginState { id }, FieldValue::State(state))
                                })
                                .await
                        })
                    },
                )
                .into_element(),
            );
        }
    }
    view().gap(px(12.)).child(rows)
}
