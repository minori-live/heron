use super::{Session, worker::State};
use crate::{
    app::action,
    i18n::message,
    plugin_instance::{self, Choice},
};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_project_document::live::*;
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) fn rack(s: Rc<Session>, state: &State) -> impl IntoElement + use<> {
    let mut rows = Vec::new();
    if !state.running {
        let choices = [
            ("Audio", ChannelKind::Audio),
            ("Instrument", ChannelKind::Instrument),
            ("Aux", ChannelKind::Aux),
        ]
        .into_iter()
        .map(|(name, kind)| {
            let s = s.clone();
            let number = state.rig.channels.iter().filter(|c| c.kind == kind).count() + 1;
            let name = message(name);
            action(message("Add {kind}").replace("{kind}", &name), move || {
                s.edit(vec![LiveEdit::Rig(RigEdit::AddChannel(LiveChannel {
                    id: s.operation(),
                    kind: kind.clone(),
                    name: format!("{name} {number}"),
                    output: Some("output-1-2".into()),
                }))])
            })
        })
        .collect::<Vec<_>>();
        rows.push(view().flex_row().gap_2().child(choices).into_element());
        for c in state
            .rig
            .channels
            .iter()
            .filter(|c| !matches!(c.kind, ChannelKind::Output | ChannelKind::Master))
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
            let mut row = view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text(c.name.clone()));
            for (label, bundled) in [("Add bundled plug-in", true), ("Browse plug-in", false)] {
                let scan = s.clone();
                row = row.child(action(label, move || {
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
            for dst in state
                .rig
                .channels
                .iter()
                .filter(|d| d.kind == ChannelKind::Aux && d.id != c.id)
            {
                if state
                    .rig
                    .sends
                    .iter()
                    .any(|send| send.source == c.id && send.destination == dst.id)
                {
                    continue;
                }
                let bus = dst.id.clone();
                let source = c.id.clone();
                let s = s.clone();
                row = row.child(action(
                    message("Send to {channel}").replace("{channel}", &dst.name),
                    move || {
                        s.edit(vec![LiveEdit::Rig(RigEdit::AddSend(LiveSend {
                            id: s.operation(),
                            source: source.clone(),
                            destination: bus.clone(),
                            tap: SendTap::Post,
                        }))])
                    },
                ));
            }
            let s = s.clone();
            let is_instrument = c.kind == ChannelKind::Instrument;
            rows.push(
                row.child(dynamic(move || {
                    options.get().map(|classes| {
                        let mut list = Vec::new();
                        for class in classes {
                            let instrument = class.instrument;
                            if instrument && !is_instrument {
                                continue;
                            }
                            let s = s.clone();
                            let channel = channel.clone();
                            list.push(
                                action(class.name, move || {
                                    let mut locator = class.locator.clone();
                                    if let Some(id) = &class.builtin {
                                        locator.artifact_path = format!("builtin:{id}");
                                    }
                                    let id = s.operation();
                                    let edit = if instrument {
                                        LiveEdit::AddInstrument {
                                            id: id.clone(),
                                            channel: channel.clone(),
                                            locator,
                                        }
                                    } else {
                                        LiveEdit::AddPlugin {
                                            id: id.clone(),
                                            channel: channel.clone(),
                                            slot,
                                            locator,
                                        }
                                    };
                                    options.set(None);
                                    let mut edits = vec![edit];
                                    if !class.audio.is_default() {
                                        edits.push(LiveEdit::ConfigurePlugin {
                                            id,
                                            audio: class.audio.clone(),
                                        });
                                    }
                                    s.edit(edits)
                                })
                                .into_element(),
                            );
                        }
                        list.push(action("Cancel", move || options.set(None)).into_element());
                        view().flex_row().gap_2().child(list)
                    })
                }))
                .into_element(),
            );
        }
        let sources = crate::plugin_routing::Sources::live(&state.rig);
        for p in &state.rig.plugins {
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
            rows.push(
                view()
                    .gap_1()
                    .child(text(format!("{} · {}", p.channel, p.locator.native_id)))
                    .child(controls)
                    .into_element(),
            );
        }
    } else {
        for plugin in &state.rig.plugins {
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
    view().gap_2().child(rows)
}
