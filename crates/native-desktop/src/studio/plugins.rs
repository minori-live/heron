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
mod editor_routing;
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
    keep_when_frozen: bool,
}

impl Instance {
    fn matches(&self, slot: &StudioPlugin) -> bool {
        self.state_id == slot.state_id && self.audio == slot.slot.audio
    }
}

#[derive(Default)]
pub(crate) struct Rack {
    pub(super) low_latency: std::cell::Cell<bool>,
    pub(super) latency_output: RefCell<String>,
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
    pub(super) fn retires(&self, handle: &str, state: &Snapshot, rate: u32) -> bool {
        // Never dismiss an editor belonging to Analysis on a Studio graph change.
        self.active.borrow().iter().any(|(id, instance)| {
            instance.handle == handle
                && (instance.rate != rate
                    || !state
                        .plugins
                        .iter()
                        .any(|p| &p.slot.id == id && instance.matches(p)))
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
                    let (state, pending_baseline) = if let Some(active) = current {
                        // Rebuilding a processor at another sample rate is not a
                        // save. Preserve edits made in the editor before playback.
                        let state = plugin_instance::state(audio, &active.handle).await?;
                        let changed =
                            state_digest(&state).map_err(|e| e.to_string())? != active.baseline;
                        (state, changed.then_some(active.baseline))
                    } else {
                        (
                            doc.plugin_state(data.id.clone(), state.revision).await?,
                            None,
                        )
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
                        baseline: pending_baseline.unwrap_or(baseline),
                        keep_when_frozen: false,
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
            .borrow_mut()
            .get_mut(id)
            .filter(|a| a.matches(slot))
        {
            instance.keep_when_frozen = true;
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
        let mut instance = candidate.slots.remove(id).ok_or("Inactive plug-in slot")?;
        instance.keep_when_frozen = true;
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
                !state
                    .plugins
                    .iter()
                    .any(|p| &p.slot.id == *id && instance.matches(p))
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
        let document = state;
        let playback = super::freeze::playback(state)?;
        let state = playback.as_ref();
        let mut graph = arrangement::graph(state, rate)?;
        let options = crate::preferences::options::Options::read().map_err(|e| e.to_string())?;
        if options.software_monitoring == Some(false) {
            for c in graph.channels.iter_mut().filter(|c| c.kind != "instrument") {
                c.input_monitoring = false;
            }
        }
        if self.low_latency.get() {
            let preferred = self.latency_output.borrow();
            let target = graph
                .channels
                .iter()
                .filter(|c| c.kind == "output")
                .find(|c| c.id == *preferred)
                .or_else(|| graph.channels.iter().find(|c| c.kind == "output"))
                .ok_or("No Output")?;
            graph.latency_policy = heron_dsp_runtime::protocol::LiveLatencyPolicy::LowLatency {
                target_output_channel_id: target.id.clone(),
                plugin_budget_samples: rate * options.latency_budget_ms.unwrap_or(5).min(50) / 1000,
            };
        }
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
        // A frozen processor can still be edited. Retain it outside the audio
        // graph until capture invalidates the freeze or the slot is replaced.
        if state.plugins.len() != document.plugins.len() {
            let active = self.active.borrow();
            for p in &document.plugins {
                if let Some(instance) = active.get(&p.slot.id)
                    && instance.keep_when_frozen
                    && instance.matches(p)
                    && !state
                        .plugins
                        .iter()
                        .any(|playing| playing.slot.id == p.slot.id)
                {
                    candidate.slots.insert(p.slot.id.clone(), instance.clone());
                }
            }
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

// The mixer publishes its new rows before the playback graph is ready.
// Keep only the latest click during the operation and resolve it against
// the surviving slot. Closing or switching documents clears the request.
pub(super) fn watch_pending_editor(session: &Rc<Session>) {
    let busy = session.busy;
    let session = Rc::downgrade(session);
    effect(move || {
        if !busy.get()
            && let Some(session) = session.upgrade()
            && let Some(id) = session.pending_editor.take()
        {
            access_slot(session, id);
        }
    });
}

fn access_slot(s: Rc<Session>, id: String) {
    if s.busy.get_untracked() {
        s.pending_editor.replace(Some(id));
        return;
    }
    let Some(state) = s.state.get_untracked() else {
        return;
    };
    let Some(slot) = state.plugins.iter().find(|p| p.slot.id == id) else {
        return;
    };
    let name = state
        .channels
        .iter()
        .find(|channel| channel.id == slot.slot.channel && !channel.name.trim().is_empty())
        .map_or_else(
            || slot.slot.name.clone(),
            |channel| format!("{} — {}", channel.name, slot.slot.name),
        );
    s.busy.set(true);
    s.tasks.spawn(async move {
        let result = async {
            let doc = s
                .document
                .borrow()
                .clone()
                .ok_or("Open a Studio document")?;
            if s.unavailable_plugins
                .with_untracked(|errors| errors.contains_key(&id))
                && s.deployed.get()
                && super::freeze::playback(&state)?
                    .plugins
                    .iter()
                    .any(|p| p.slot.id == id && p.enabled)
            {
                s.deploy(&doc, &state).await?;
                if let Some(reason) = s
                    .unavailable_plugins
                    .with_untracked(|errors| errors.get(&id).cloned())
                {
                    return Err(reason);
                }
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
            s.editor.open_existing(handle, name).await
        }
        .await;
        s.status.set(result.err().unwrap_or_default());
        s.busy.set(false);
    });
}

mod drag;
pub(super) use drag::InsertDrag;
mod strip;
pub(super) use strip::{input_slot, inserts};
