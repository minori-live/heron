//! Application MIDI bindings follow the current Studio document. Only the
//! active workspace owns the embedded MIDI control event drain.
mod model;
mod profile_editor;
mod settings;
#[cfg(test)]
mod tests;
mod transforms;
use super::{Document, Edit, Session, Snapshot};
use crate::{audio::AudioSession, i18n::message};
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, MidiControlEvent, MidiInputPort, MidiSyncPreferences,
    MixerParameterPreview, ParameterGesture, PluginParameter,
};
use model::Input;
use model::*;
use nsh_core::{prelude::*, storage::Storage};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
    time::Duration,
};

const STORAGE_KEY: &str = "studio-midi-control";
#[derive(Clone, PartialEq)]
struct Learn {
    target: Target,
    port: Option<String>,
    input: Input,
    profile: Option<String>,
    replace: Option<String>,
}
#[derive(Default)]
struct Motion {
    pressed: BTreeSet<String>,
    time: HashMap<String, u64>,
}
struct Controller {
    prefs: Signal<Rc<Preferences>>,
    learn: Signal<Option<Learn>>,
    ports: Signal<Vec<MidiInputPort>>,
    motion: RefCell<Motion>,
    parameters: Signal<Option<(String, Vec<PluginParameter>)>>,
    studio: Rc<Session>,
    command: Rc<dyn Fn(&str)>,
}
impl Controller {
    fn save(&self, mut prefs: Preferences) -> Result<(), String> {
        prefs.validate()?;
        let json = serde_json::to_string(&prefs).map_err(|e| e.to_string())?;
        Storage::set_item(STORAGE_KEY, &json).map_err(|e| e.to_string())?;
        self.prefs.set(Rc::new(prefs));
        self.motion.replace(Motion::default());
        Ok(())
    }
    fn change(&self, edit: impl FnOnce(&mut Preferences)) {
        let mut prefs = (*self.prefs.get_untracked()).clone();
        edit(&mut prefs);
        if let Err(e) = self.save(prefs) {
            self.studio.status.set(e);
        }
    }
    fn learn_event(&self, learn: &Learn, events: &[MidiControlEvent]) -> Result<(), String> {
        let prefs = self.prefs.get_untracked();
        let Some(e) = events.iter().find(|e| {
            !prefs.disabled_ports.contains(&e.port_id)
                && learn.port.as_ref().is_none_or(|p| p == &e.port_id)
                && (!matches!(
                    e.kind,
                    heron_dsp_runtime::protocol::MidiControlEventKind::Note { .. }
                ) || matches!(
                    learn.target,
                    Target::ApplicationCommand { .. }
                        | Target::Mixer {
                            behavior: Some(Behavior::Toggle),
                            ..
                        }
                ))
        }) else {
            return Ok(());
        };
        let (address, _) = Address::event(e);
        let input = if address.kind == Kind::Note {
            Input::Note
        } else if learn.input == Input::Note {
            Input::Absolute
        } else {
            learn.input
        };
        let mut next = (*prefs).clone();
        let id = learn.replace.clone().unwrap_or_else(|| {
            loop {
                let id = self.studio.next_operation();
                if !next.bindings.iter().any(|b| b.id == id) {
                    break id;
                }
            }
        });
        next.bindings.retain(|b| b.id != id);
        next.bindings.push(Binding {
            id,
            address,
            input,
            target: learn.target.clone(),
            transform_profile_id: learn.profile.clone(),
        });
        self.save(next)?;
        self.learn.set(None);
        Ok(())
    }
    async fn configure(&self, ports: &BTreeSet<String>, all: bool) -> Result<(), String> {
        let preferences = MidiSyncPreferences {
            enabled: false,
            source_port_id: None,
            source_port_name: None,
            input_offsets_ms: Default::default(),
            control_port_ids: ports.clone(),
            capture_all_controls: all,
        };
        match self
            .studio
            .audio
            .request(ControlCommand::ConfigureMidiInput { preferences })
            .await?
        {
            ControlResult::MidiInputSnapshot { midi_input } => {
                self.ports.set(midi_input.ports);
                Ok(())
            }
            _ => Err(message("Could not configure MIDI input")),
        }
    }
    async fn poll(self: Rc<Self>, live: Signal<bool>) {
        let mut configured: Option<(Rc<Preferences>, Option<Learn>)> = None;
        loop {
            timer(Duration::from_millis(20)).await;
            if live.get_untracked() {
                if configured.take().is_some() {
                    self.learn.set(None);
                    self.parameters.set(None);
                    self.motion.replace(Motion::default());
                }
                continue;
            }
            let prefs = self.prefs.get_untracked();
            let learn = self.learn.get_untracked();
            if configured.is_none() {
                // Live may have collected events while this workspace was inactive.
                let _ = self.studio.audio.host.drain_midi_control_events();
            }
            if !configured
                .as_ref()
                .is_some_and(|(old, previous)| Rc::ptr_eq(old, &prefs) && previous == &learn)
            {
                let mut ports = prefs
                    .bindings
                    .iter()
                    .map(|b| b.address.port_id.clone())
                    .collect::<BTreeSet<_>>();
                if let Some(Some(port)) = learn.as_ref().map(|l| &l.port) {
                    ports.insert(port.clone());
                }
                ports.retain(|p| !prefs.disabled_ports.contains(p));
                let configuration = (ports, learn.as_ref().is_some_and(|l| l.port.is_none()));
                if let Err(e) = self.configure(&configuration.0, configuration.1).await {
                    self.studio.status.set(e);
                    timer(Duration::from_secs(1)).await;
                    continue;
                }
                configured = Some((prefs.clone(), learn.clone()));
            }
            // A recording holds the document lease until Stop. Mapped
            // transport commands must still reach the coordinator.
            if live.get_untracked() {
                continue;
            }
            let events = self.studio.audio.host.drain_midi_control_events();
            if events.is_empty() {
                continue;
            }
            if let Some(learn) = learn {
                if let Err(e) = self.learn_event(&learn, &events) {
                    self.studio.status.set(e);
                }
            } else {
                self.dispatch(&prefs, &events).await;
            }
        }
    }
    async fn dispatch(&self, prefs: &Preferences, events: &[MidiControlEvent]) {
        let mut continuous: Vec<(&Binding, u8, u64)> = Vec::new();
        for e in events {
            let (address, value) = Address::event(e);
            if prefs.disabled_ports.contains(&address.port_id) {
                continue;
            }
            for binding in prefs
                .bindings
                .iter()
                .filter(|b| b.address.matches(&address))
            {
                if binding.target.continuous() {
                    if let Some(pending) =
                        continuous.iter_mut().find(|(b, _, _)| b.id == binding.id)
                    {
                        *pending = (binding, value, e.timestamp_microseconds);
                    } else {
                        continuous.push((binding, value, e.timestamp_microseconds));
                    }
                    continue;
                }
                let absolute = matches!(
                    &binding.target,
                    Target::Mixer {
                        behavior: Some(Behavior::Absolute),
                        ..
                    }
                );
                if !absolute && address.kind == Kind::ControlChange {
                    let mut motion = self.motion.borrow_mut();
                    if value < 64 {
                        motion.pressed.remove(&binding.id);
                        continue;
                    }
                    if !motion.pressed.insert(binding.id.clone()) {
                        continue;
                    }
                }
                if let Target::ApplicationCommand { command } = &binding.target {
                    (self.command)(command);
                    continue;
                }
                self.apply(prefs, binding, value, e.timestamp_microseconds)
                    .await;
            }
        }
        for (binding, value, time) in continuous {
            self.apply(prefs, binding, value, time).await;
        }
    }
    fn normalized(
        &self,
        prefs: &Preferences,
        b: &Binding,
        value: u8,
        time: u64,
        current: f64,
    ) -> Option<f64> {
        let profile = b
            .transform_profile_id
            .as_ref()
            .and_then(|id| prefs.profiles().find(|p| &p.id == id))?;
        match b.input {
            Input::Note => None,
            Input::Absolute => profile.shape.absolute(value),
            Input::Relative { encoding } => {
                let delta = encoding.delta(value);
                if delta == 0 {
                    return None;
                }
                let elapsed = self
                    .motion
                    .borrow_mut()
                    .time
                    .insert(b.id.clone(), time)
                    .and_then(|old| time.checked_sub(old))
                    .unwrap_or(0);
                let rate = if elapsed > 0 {
                    1e6 / elapsed as f64
                } else {
                    0.
                };
                profile.shape.relative(delta, rate, current)
            }
        }
    }
    async fn apply(&self, prefs: &Preferences, b: &Binding, v: u8, time: u64) {
        let s = &self.studio;
        let Some(state) = s.state.get_untracked() else {
            return;
        };
        let Some(doc) = s.document.borrow().clone() else {
            return;
        };
        if s.busy.get_untracked() {
            return;
        }
        s.busy.set(true);
        if let Err(e) = self.edit_target(prefs, b, v, time, &doc, &state).await {
            s.status.set(e);
        }
        s.busy.set(false);
    }
    async fn edit_target(
        &self,
        prefs: &Preferences,
        b: &Binding,
        v: u8,
        time: u64,
        doc: &Document,
        state: &Snapshot,
    ) -> Result<(), String> {
        let s = &self.studio;
        match &b.target {
            Target::Mixer {
                channel_index,
                parameter,
                behavior,
            } => {
                let sorted = ordered(state);
                let Some(c) = sorted.get(usize::from(*channel_index)) else {
                    return Ok(());
                };
                let (name, value) = match parameter {
                    Parameter::Gain => {
                        let Some(n) = self.normalized(prefs, b, v, time, (c.gain_db + 90.) / 102.)
                        else {
                            return Ok(());
                        };
                        let value = n * 102. - 90.;
                        ("gainDb", value)
                    }
                    Parameter::Pan => {
                        let Some(n) = self.normalized(prefs, b, v, time, (c.pan + 1.) / 2.) else {
                            return Ok(());
                        };
                        let value = n * 2. - 1.;
                        ("pan", value)
                    }
                    Parameter::Mute | Parameter::Solo => {
                        let mute = *parameter == Parameter::Mute;
                        let on = if *behavior == Some(Behavior::Absolute) {
                            v != 0
                        } else if mute {
                            !c.muted
                        } else {
                            !c.soloed
                        };
                        if mute {
                            ("muted", f64::from(on))
                        } else {
                            ("soloed", f64::from(on))
                        }
                    }
                };
                let preview = MixerParameterPreview {
                    target: "channel".into(),
                    id: c.id.clone(),
                    parameter: name.into(),
                    value,
                };
                let next = doc
                    .edit(
                        Edit::HardwareControl(preview.clone()),
                        state,
                        s.next_operation(),
                    )
                    .await?;
                s.state.set(Some(next));
                if s.deployed.get()
                    && !matches!(
                        s.audio
                            .request(ControlCommand::PreviewMixerParameter { preview })
                            .await?,
                        ControlResult::Accepted
                    )
                {
                    return Err(message("Mixer did not accept this edit"));
                }
            }
            Target::PluginParameter {
                control_alias,
                parameter_key,
            } => {
                let Some(slot) = state
                    .plugins
                    .iter()
                    .find(|p| p.control_alias.as_ref() == Some(control_alias))
                else {
                    return Ok(());
                };
                let Some(handle) = s.rack.active_handle(&slot.slot.id) else {
                    return Ok(());
                };
                let params =
                    crate::plugin_instance::controllable_parameters(&s.audio, &handle).await?;
                let Some(p) = params
                    .into_iter()
                    .find(|p| p.parameter_key == *parameter_key)
                else {
                    return Ok(());
                };
                let width = p.max_value - p.min_value;
                if width <= 0. {
                    return Ok(());
                }
                let Some(n) = self.normalized(prefs, b, v, time, (p.value - p.min_value) / width)
                else {
                    return Ok(());
                };
                write_parameter(&s.audio, &handle, parameter_key, p.min_value + n * width).await?;
                let mut next = state.clone();
                s.rack
                    .capture_changed(
                        &s.audio,
                        doc,
                        &mut next,
                        s.next_operation(),
                        Some(&slot.slot.id),
                    )
                    .await?;
                s.state.set(Some(next));
            }
            Target::ApplicationCommand { .. } => {}
        }
        Ok(())
    }
}
fn ordered(state: &Snapshot) -> Vec<&heron_project_document::Channel> {
    // The document already orders channel rows by their unique sort_order.
    let mut channels: Vec<_> = state.channels.iter().collect();
    channels.sort_by_key(|c| match c.kind.as_str() {
        "audio" => 0,
        "instrument" => 1,
        "aux" => 2,
        "master" => 3,
        _ => 4,
    });
    channels
}
async fn write_parameter(
    audio: &AudioSession,
    id: &str,
    key: &str,
    value: f64,
) -> Result<(), String> {
    match audio
        .request(ControlCommand::SetPluginParameter {
            instance_id: id.into(),
            parameter_key: key.into(),
            value,
            gesture: ParameterGesture::Perform,
        })
        .await?
    {
        ControlResult::Accepted => Ok(()),
        _ => Err(message("Plug-in did not accept its parameter")),
    }
}
pub(crate) fn panel(
    studio: Rc<Session>,
    live: Signal<bool>,
    tab: Signal<super::Tab>,
    command: Rc<dyn Fn(&str)>,
) -> impl IntoElement {
    let load = Storage::get_item(STORAGE_KEY)
        .map(|s| serde_json::from_str(&s))
        .or_else(|| {
            crate::preferences::get()
                .midi_control
                .clone()
                .map(serde_json::from_value)
        });
    let prefs = load
        .transpose()
        .map_err(|e| e.to_string())
        .and_then(|p: Option<Preferences>| {
            let mut prefs = p.unwrap_or_default();
            prefs.validate()?;
            Ok(prefs)
        })
        .unwrap_or_else(|e| {
            studio.status.set(e);
            Preferences::default()
        });
    let controls = Rc::new(Controller {
        prefs: signal(Rc::new(prefs)),
        learn: signal(None),
        ports: signal(Vec::new()),
        motion: RefCell::default(),
        parameters: signal(None),
        studio,
        command,
    });
    spawn(controls.clone().poll(live));
    let learn = controls.learn;
    effect(move || {
        if live.get() || tab.get() != super::Tab::Settings {
            learn.set(None);
        }
    });
    view()
        .style_with(move |style| if live.get() { style.hidden() } else { style })
        .child(settings::panel(controls))
}
