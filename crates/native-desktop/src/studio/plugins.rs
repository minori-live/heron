use super::Session;
use crate::{
    arrangement,
    audio::AudioSession,
    builtin,
    document::{Document, Edit, Snapshot},
    plugin_instance,
};
use heron_dsp_runtime::protocol::{LivePluginInstance, PluginLocator};
use heron_project_document::studio_plugins::{PluginEdit, PluginSlot, StudioPlugin, state_digest};
use nsh_core::prelude::*;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
mod picker;
#[cfg(test)]
mod tests;

#[derive(Clone)]
struct Instance {
    handle: String,
    state_id: i64,
    rate: u32,
    audio: heron_project_document::plugin_audio::PluginAudio,
    latency: u32,
    tail: Option<u32>,
    baseline: [u8; 32],
}

#[derive(Default)]
pub(crate) struct Rack {
    active: RefCell<BTreeMap<String, Instance>>,
    retired: RefCell<BTreeSet<String>>,
}
#[derive(Default)]
pub(crate) struct PluginCandidate {
    pub plugins: Vec<LivePluginInstance>,
    slots: BTreeMap<String, Instance>,
    owned: BTreeSet<String>,
    unavailable: BTreeMap<String, String>,
}

fn installed(slot: &PluginSlot) -> Result<PluginLocator, String> {
    if let Some(id) = &slot.builtin {
        return builtin::resolve(id, &slot.locator, slot.instrument);
    }
    std::fs::metadata(&slot.locator.artifact_path)
        .map_err(|error| format!("{} ({error})", slot.locator.artifact_path))?;
    Ok(slot.locator.clone())
}

pub(super) fn missing_sources(slots: &[StudioPlugin]) -> BTreeMap<String, String> {
    slots
        .iter()
        .filter_map(|row| {
            installed(&row.slot)
                .err()
                .map(|error| (row.slot.id.clone(), error))
        })
        .collect()
}

impl Rack {
    pub(super) fn active_handle(&self, slot_id: &str) -> Option<String> {
        self.active
            .borrow()
            .get(slot_id)
            .map(|instance| instance.handle.clone())
    }
    pub(super) fn keeps(&self, handle: &str, state: &Snapshot, rate: u32) -> bool {
        let Ok(state) = super::freeze::playback(state) else {
            return false;
        };
        let active = self.active.borrow();
        state.plugins.iter().any(|p| {
            active.get(&p.slot.id).is_some_and(|v| {
                v.handle == handle
                    && v.state_id == p.state_id
                    && v.rate == rate
                    && v.audio == p.slot.audio
            })
        })
    }
    async fn candidate(
        &self,
        audio: &AudioSession,
        doc: &Document,
        state: &Snapshot,
        rate: u32,
        operation: String,
        reuse: bool,
    ) -> Result<PluginCandidate, String> {
        let mut candidate = PluginCandidate::default();
        let active = self.active.borrow().clone();
        let result = async {
            for (i, slot) in state.plugins.iter().enumerate() {
                let data = &slot.slot;
                let current = active
                    .get(&data.id)
                    .filter(|old| old.state_id == slot.state_id);
                if !slot.enabled && (!reuse || current.is_none()) {
                    continue;
                }
                let instance = if let Some(active) =
                    current.filter(|a| reuse && a.rate == rate && a.audio == data.audio)
                {
                    active.clone()
                } else {
                    let locator = match installed(data) {
                        Ok(locator) => locator,
                        Err(error) if reuse => {
                            candidate.unavailable.insert(data.id.clone(), error);
                            continue;
                        }
                        Err(error) => return Err(format!("{}: {error}", data.name)),
                    };
                    let state = if let Some(active) = current {
                        plugin_instance::state(audio, &active.handle).await?
                    } else {
                        doc.plugin_state(data.id.clone(), state.revision).await?
                    };
                    let handle = format!("{operation}-p{i}");
                    let (latency, tail) = match plugin_instance::load(
                        audio,
                        &handle,
                        plugin_instance::Load {
                            locator,
                            instrument: data.instrument,
                            state,
                            rate,
                            ara_factory_class_id: data.ara_factory_class_id.clone(),
                            routing: &data.audio,
                        },
                    )
                    .await
                    {
                        Ok(timing) => timing,
                        Err(error) if reuse => {
                            candidate.unavailable.insert(data.id.clone(), error);
                            continue;
                        }
                        Err(error) => return Err(format!("{}: {error}", data.name)),
                    };
                    candidate.owned.insert(handle.clone());
                    let baseline = state_digest(&plugin_instance::state(audio, &handle).await?)
                        .map_err(|e| e.to_string())?;
                    Instance {
                        handle,
                        state_id: slot.state_id,
                        rate,
                        audio: data.audio.clone(),
                        latency,
                        tail,
                        baseline,
                    }
                };
                candidate.plugins.push(LivePluginInstance {
                    instance_id: instance.handle.clone(),
                    instance_generation: 1,
                    channel_id: data.channel.clone(),
                    role: if data.instrument {
                        "instrument"
                    } else {
                        "insert"
                    }
                    .into(),
                    slot_order: data.slot,
                    audio_mode: data.audio.mode,
                    duplicate_mono_output: data.audio.duplicate_mono_output,
                    enabled: slot.enabled,
                    aux_input_buses: data.audio.buses.clone(),
                    latency_samples: instance.latency,
                    tail_samples: instance.tail,
                });
                candidate.slots.insert(data.id.clone(), instance);
            }
            Ok(())
        }
        .await;
        if let Err(e) = result {
            self.retire(audio, &mut candidate).await?;
            return Err(e);
        }
        Ok(candidate)
    }
    pub(crate) async fn prepare(
        &self,
        audio: &AudioSession,
        doc: &Document,
        state: &Snapshot,
        rate: u32,
        operation: String,
    ) -> Result<PluginCandidate, String> {
        self.candidate(audio, doc, state, rate, operation, false)
            .await
    }
    pub(super) async fn open_slot(
        &self,
        audio: &AudioSession,
        doc: &Document,
        state: &Snapshot,
        id: &str,
        operation: String,
    ) -> Result<String, String> {
        let mut selected = state.clone();
        selected.plugins.retain(|p| p.slot.id == id);
        let slot = selected.plugins.first_mut().ok_or("Missing plug-in slot")?;
        if let Some(instance) = self
            .active
            .borrow()
            .get(id)
            .filter(|a| a.state_id == slot.state_id && a.audio == slot.slot.audio)
        {
            return Ok(instance.handle.clone());
        }
        slot.enabled = true;
        let rate = audio.host.telemetry().sample_rate;
        let mut candidate = self
            .candidate(
                audio,
                doc,
                &selected,
                if rate == 0 {
                    arrangement::PROJECT_SAMPLE_RATE
                } else {
                    rate
                },
                operation,
                true,
            )
            .await?;
        if let Some(reason) = candidate.unavailable.remove(id) {
            return Err(reason);
        }
        let instance = candidate.slots.remove(id).ok_or("Inactive plug-in slot")?;
        let handle = instance.handle.clone();
        if let Some(old) = self.active.borrow_mut().insert(id.into(), instance) {
            self.retired.borrow_mut().insert(old.handle);
        }
        Ok(handle)
    }

    pub(super) async fn prune_editors(
        &self,
        audio: &AudioSession,
        state: &Snapshot,
        editor: &crate::editor::Editor,
    ) -> Result<(), String> {
        let removed = self
            .active
            .borrow()
            .iter()
            .filter(|(id, instance)| {
                !state.plugins.iter().any(|p| {
                    &p.slot.id == *id
                        && p.state_id == instance.state_id
                        && p.slot.audio == instance.audio
                })
            })
            .map(|(id, instance)| (id.clone(), instance.handle.clone()))
            .collect::<Vec<_>>();
        for (id, handle) in removed {
            if editor.project_instance().as_ref() == Some(&handle) {
                editor.release().await?;
            }
            plugin_instance::unload(audio, &handle).await?;
            self.active.borrow_mut().remove(&id);
        }
        Ok(())
    }
    async fn cleanup(&self, audio: &AudioSession) -> Result<(), String> {
        let ids = self.retired.borrow().iter().cloned().collect::<Vec<_>>();
        for id in ids {
            plugin_instance::unload(audio, &id).await?;
            self.retired.borrow_mut().remove(&id);
        }
        Ok(())
    }
    pub(crate) async fn retire(
        &self,
        audio: &AudioSession,
        candidate: &mut PluginCandidate,
    ) -> Result<(), String> {
        // Offline and unsubmitted candidates are never graph leases.
        let mut error = None;
        for id in std::mem::take(&mut candidate.owned) {
            if let Err(err) = plugin_instance::unload(audio, &id).await {
                self.retired.borrow_mut().insert(id);
                error = Some(err);
            }
        }
        error.map_or(Ok(()), Err)
    }
    pub(crate) async fn deploy(
        &self,
        audio: &AudioSession,
        doc: &Document,
        state: &Snapshot,
        operation: String,
    ) -> Result<BTreeMap<String, String>, String> {
        let rate = audio.host.telemetry().sample_rate;
        if rate == 0 {
            return Err("Start audio before playing the arrangement".into());
        }
        let playback = super::freeze::playback(state)?;
        let state = playback.as_ref();
        let mut graph = arrangement::graph(state, rate)?;
        let mut candidate = self
            .candidate(audio, doc, state, rate, operation.clone(), true)
            .await?;
        graph.plugins = std::mem::take(&mut candidate.plugins);
        if let Err(err) = arrangement::deploy_graph(
            audio,
            graph,
            state.path.to_string_lossy().into_owned(),
            operation,
        )
        .await
        {
            // Retain candidate instances until a later confirmed publication.
            // The host may have lost its acknowledgement after switching.
            self.retired.borrow_mut().extend(candidate.owned);
            return Err(err);
        }
        let kept: BTreeSet<_> = candidate.slots.values().map(|i| i.handle.clone()).collect();
        let old = self.active.replace(candidate.slots);
        self.retired.borrow_mut().extend(
            old.into_values()
                .map(|v| v.handle)
                .filter(|id| !kept.contains(id)),
        );
        self.cleanup(audio).await?;
        Ok(candidate.unavailable)
    }
    pub(crate) async fn release(
        &self,
        audio: &AudioSession,
        state: &Snapshot,
        operation: String,
    ) -> Result<(), String> {
        if self.active.borrow().is_empty() && self.retired.borrow().is_empty() {
            return Ok(());
        }
        let rate = audio.host.telemetry().sample_rate;
        let mut graph = arrangement::graph(
            state,
            if rate == 0 {
                arrangement::PROJECT_SAMPLE_RATE
            } else {
                rate
            },
        )?;
        graph.plugins.clear();
        graph.midi_clips.clear();
        graph.clips.clear();
        graph.sends.clear();
        for ch in &mut graph.channels {
            ch.muted = true;
            ch.input_monitoring = false;
        }
        arrangement::deploy_graph(
            audio,
            graph,
            state.path.to_string_lossy().into_owned(),
            operation,
        )
        .await?;
        self.retired
            .borrow_mut()
            .extend(self.active.take().into_values().map(|s| s.handle));
        self.cleanup(audio).await
    }
    pub(crate) async fn capture(
        &self,
        audio: &AudioSession,
        doc: &Document,
        current: &mut Snapshot,
        operation: String,
    ) -> Result<(), String> {
        self.capture_changed(audio, doc, current, operation, None)
            .await
    }
    pub(super) async fn capture_changed(
        &self,
        audio: &AudioSession,
        doc: &Document,
        current: &mut Snapshot,
        operation: String,
        hardware_slot: Option<&str>,
    ) -> Result<(), String> {
        for (i, p) in current.plugins.clone().iter().enumerate() {
            if hardware_slot.is_some_and(|id| id != p.slot.id) {
                continue;
            }
            let Some(instance) = self
                .active
                .borrow()
                .get(&p.slot.id)
                .filter(|v| v.state_id == p.state_id)
                .cloned()
            else {
                continue;
            };
            let state = plugin_instance::state(audio, &instance.handle).await?;
            let digest = state_digest(&state).map_err(|e| e.to_string())?;
            if digest == instance.baseline {
                continue;
            }
            let edit = if hardware_slot.is_some() {
                PluginEdit::ControllerState {
                    id: p.slot.id.clone(),
                    envelope: state,
                }
            } else {
                PluginEdit::State {
                    id: p.slot.id.clone(),
                    envelope: state,
                }
            };
            *current = doc
                .edit(
                    Edit::Plugin(edit),
                    current,
                    format!("{operation}-capture-{i}"),
                )
                .await?;
            if let Some(active) = self.active.borrow_mut().get_mut(&p.slot.id) {
                active.baseline = digest;
                active.state_id = current.revision;
            }
        }
        Ok(())
    }
}

fn access_slot(s: Rc<Session>, id: String, name: String, retry: bool) {
    if s.busy.get_untracked() {
        return;
    }
    s.busy.set(true);
    s.tasks.spawn(async move {
        let result = async {
            let state = s.state.get_untracked().ok_or("Open a Studio document")?;
            let doc = s
                .document
                .borrow()
                .clone()
                .ok_or("Open a Studio document")?;
            if retry
                && s.deployed.get()
                && super::freeze::playback(&state)?
                    .plugins
                    .iter()
                    .any(|p| p.slot.id == id && p.enabled)
            {
                s.deploy(&doc, &state).await?;
                return s
                    .unavailable_plugins
                    .with_untracked(|errors| match errors.get(&id) {
                        Some(reason) => Err(reason.clone()),
                        None => Ok(()),
                    });
            }
            let handle = match s
                .rack
                .open_slot(&s.audio, &doc, &state, &id, s.next_operation())
                .await
            {
                Ok(handle) => handle,
                Err(reason) => {
                    s.unavailable_plugins.update(|errors| {
                        errors.insert(id.clone(), reason.clone());
                    });
                    return Err(reason);
                }
            };
            s.unavailable_plugins.update(|errors| {
                errors.remove(&id);
            });
            if retry {
                Ok(())
            } else {
                s.editor.open_existing(handle, name).await
            }
        }
        .await;
        s.status.set(result.err().unwrap_or_default());
        s.busy.set(false);
    });
}

pub(crate) fn panel(s: Rc<Session>, state: &Snapshot) -> impl IntoElement + use<> {
    let mut rows = Vec::new();
    let sources = crate::plugin_routing::Sources::studio(state);
    for slot in &state.plugins {
        let StudioPlugin { slot, enabled, .. } = slot;
        let id = slot.id.clone();
        let name = slot.name.clone();
        let enabled = *enabled;
        let toggle = s.clone();
        let bypass = id.clone();
        let remove = s.clone();
        let remove_id = id.clone();
        let open = s.clone();
        let route = s.clone();
        let route_id = id.clone();
        let routing = crate::plugin_routing::panel(
            s.tasks,
            crate::plugin_routing::Slot {
                locator: slot.locator.clone(),
                builtin: slot.builtin.clone(),
                instrument: slot.instrument,
                audio: slot.audio.clone(),
            },
            sources.for_channel(&slot.channel),
            move |audio| {
                route.edit(Edit::Plugin(PluginEdit::Audio {
                    id: route_id.clone(),
                    audio,
                }))
            },
        );
        rows.push(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text(format!("{} · {}", slot.channel, name)))
                .child(routing)
                .child(crate::app::action(
                    if enabled { "Bypass" } else { "Enable" },
                    move || {
                        toggle.edit(Edit::Plugin(PluginEdit::Enable {
                            id: bypass.clone(),
                            enabled: !enabled,
                        }))
                    },
                ))
                .child(dynamic(move || {
                    let id = id.clone();
                    let name = name.clone();
                    let s = open.clone();
                    if let Some(reason) = s
                        .unavailable_plugins
                        .with(|errors| errors.get(&id).cloned())
                    {
                        view()
                            .gap_1()
                            .child(crate::i18n::caption("Plug-in unavailable · bypassed"))
                            .child(text(reason))
                            .child(crate::app::action("Retry plug-in", move || {
                                access_slot(s.clone(), id.clone(), name.clone(), true)
                            }))
                    } else {
                        view().child(crate::app::action("Open editor", move || {
                            access_slot(s.clone(), id.clone(), name.clone(), false)
                        }))
                    }
                }))
                .child(crate::app::action("Remove", move || {
                    remove.edit(Edit::Plugin(PluginEdit::Remove(remove_id.clone())))
                }))
                .into_element(),
        );
    }
    view().gap_2().child(picker::picker(s)).child(rows)
}
