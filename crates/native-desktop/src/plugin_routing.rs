use crate::{
    app::action,
    editor::Class,
    i18n::{caption, message},
    tasks::WindowTasks,
};
use heron_dsp_runtime::protocol::{
    LivePluginAuxInputBus, PluginAudioMode as Mode, PluginFormat, PluginLocator,
};
use heron_project_document::{
    live::{ChannelKind, LiveActivation},
    plugin_audio::{Connections, PluginAudio},
};
use nsh_core::prelude::*;
use std::{path::Path, rc::Rc};

pub(crate) fn preferred(class: &Class) -> PluginAudio {
    let modes = &class.supported_audio_modes;
    PluginAudio {
        mode: if modes.contains(&Mode::Stereo) {
            Mode::Stereo
        } else {
            modes.first().copied().unwrap_or_default()
        },
        ..Default::default()
    }
}

pub(crate) fn badge(mode: Mode) -> &'static str {
    match mode {
        Mode::Mono => "M",
        Mode::Stereo => "S",
        Mode::MonoToStereo => "M→S",
        Mode::DualMono => "2×M",
    }
}

pub(crate) fn label(mode: Mode) -> &'static str {
    match mode {
        Mode::Mono => "Mono",
        Mode::Stereo => "Stereo",
        Mode::MonoToStereo => "Mono to stereo",
        Mode::DualMono => "Dual mono",
    }
}

/// The processor may supply mono and let the host duplicate it. Dual mono
/// uses two independent VST3 processors and cannot carry an ARA factory.
pub(crate) fn layout(
    modes: &[Mode],
    mode: Mode,
    instrument: bool,
    format: PluginFormat,
    ara: bool,
) -> Option<PluginAudio> {
    let mono = !instrument && modes.contains(&Mode::Mono);
    let duplicate_mono_output = mono && mode == Mode::MonoToStereo && !modes.contains(&mode);
    let dual = mono && mode == Mode::DualMono && !ara && format == PluginFormat::Vst3;
    let native = modes.contains(&mode) && mode != Mode::DualMono;
    (native || duplicate_mono_output || dual).then_some(PluginAudio {
        mode,
        duplicate_mono_output,
        ..Default::default()
    })
}

pub(crate) struct Sources {
    graph: Connections,
    inputs: Vec<(String, String)>,
}
impl Sources {
    pub fn studio(s: &crate::document::Snapshot) -> Self {
        let mut graph = Connections::default();
        for c in &s.channels {
            if let Some(out) = &c.output_id {
                let width = s.route_formats.outputs.get(&c.id).copied().unwrap_or(false);
                for dest in heron_project_document::route_consumers(out, width, &s.channels) {
                    graph.add(&c.id, &dest.id)
                }
            }
        }
        for send in &s.sends {
            let width = s
                .route_formats
                .sends
                .get(&send.id)
                .copied()
                .unwrap_or(false);
            for dest in heron_project_document::route_consumers(&send.target, width, &s.channels) {
                graph.add(&send.source, &dest.id)
            }
        }
        for slot in &s.plugins {
            add_buses(&mut graph, &slot.slot.channel, &slot.slot.audio);
        }
        Self {
            graph,
            inputs: s
                .channels
                .iter()
                .filter(|c| matches!(c.kind.as_str(), "audio" | "instrument" | "aux"))
                .map(|c| (c.id.clone(), c.name.clone()))
                .collect(),
        }
    }
    pub fn live(rig: &LiveActivation) -> Self {
        let mut graph = Connections::default();
        for c in &rig.channels {
            if let Some(out) = &c.output {
                graph.add(&c.id, out)
            }
        }
        for send in &rig.sends {
            graph.add(&send.source, &send.destination);
        }
        for slot in &rig.plugins {
            add_buses(&mut graph, &slot.channel, &slot.audio);
        }
        Self {
            graph,
            inputs: rig
                .channels
                .iter()
                .filter(|c| {
                    matches!(
                        c.kind,
                        ChannelKind::Audio | ChannelKind::Instrument | ChannelKind::Aux
                    )
                })
                .map(|c| (c.id.clone(), c.name.clone()))
                .collect(),
        }
    }
    pub fn can_connect(&self, source: &str, target: &str) -> bool {
        self.graph.can_connect(source, target)
    }
    pub fn for_channel(&self, id: &str) -> Vec<(String, String)> {
        self.inputs
            .iter()
            .filter(|(source, _)| self.graph.can_connect(source, id))
            .cloned()
            .collect()
    }
}
fn add_buses(graph: &mut Connections, target: &str, audio: &PluginAudio) {
    for bus in &audio.buses {
        if let Some(source) = &bus.source_channel_id {
            graph.add(source, target);
        }
    }
}

pub(crate) struct Slot {
    pub locator: PluginLocator,
    pub builtin: Option<String>,
    pub instrument: bool,
    pub audio: PluginAudio,
}
impl Slot {
    pub(crate) fn inspect(&self) -> Result<Class, String> {
        let id = self
            .builtin
            .as_deref()
            .or_else(|| self.locator.artifact_path.strip_prefix("builtin:"));
        let locator = if let Some(id) = id {
            crate::builtin::resolve(id, &self.locator, self.instrument)?
        } else {
            self.locator.clone()
        };
        crate::editor::probe_layouts(Path::new(&locator.artifact_path))?
            .into_iter()
            .find(|c| c.class_id == locator.native_id)
            .ok_or_else(|| message("Saved plug-in class unavailable"))
    }
}

pub(crate) fn sidechain_inputs(class: Class, format: PluginFormat) -> Vec<LivePluginAuxInputBus> {
    class
        .buses
        .into_iter()
        .filter(|bus| {
            bus.direction == "input" && bus.kind == "aux" && (1..=2).contains(&bus.channels)
        })
        .filter_map(|bus| {
            let input_port_key = match (bus.port_key, format) {
                (Some(key), _) => key,
                (None, PluginFormat::Vst3) => format!("vst3:audio:input:{}", bus.index),
                (None, PluginFormat::Clap) => return None,
            };
            Some(LivePluginAuxInputBus {
                input_port_key,
                name: bus.name,
                channels: bus.channels as u8,
                source_channel_id: None,
            })
        })
        .collect()
}

pub(crate) fn route_sidechain(
    audio: &PluginAudio,
    bus: &LivePluginAuxInputBus,
    source: Option<String>,
) -> PluginAudio {
    let mut audio = audio.clone();
    audio
        .buses
        .retain(|b| b.input_port_key != bus.input_port_key);
    if source.is_some() {
        audio.buses.push(LivePluginAuxInputBus {
            source_channel_id: source,
            ..bus.clone()
        });
    }
    audio
}

pub(crate) fn panel(
    slot: Slot,
    sources: Vec<(String, String)>,
    change: impl Fn(PluginAudio) + 'static,
) -> impl IntoElement {
    let tasks = WindowTasks::here();
    let slot = Rc::new(slot);
    let result = signal(None::<Result<Class, String>>);
    let scanning = signal(false);
    let inspect = slot.clone();
    let change = Rc::new(change);
    view()
        .gap_1()
        .child(text(message(label(slot.audio.mode))))
        .child(action("Audio layout and sidechain", move || {
            if scanning.get_untracked() {
                return;
            }
            if result.get_untracked().is_some() {
                result.set(None);
                return;
            }
            scanning.set(true);
            let slot = Slot {
                locator: inspect.locator.clone(),
                builtin: inspect.builtin.clone(),
                instrument: inspect.instrument,
                audio: inspect.audio.clone(),
            };
            tasks.spawn(async move {
                result.set(Some(
                    blocking(move || slot.inspect())
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r),
                ));
                scanning.set(false);
            });
        }))
        .child(dynamic(move || {
            let mut rows = Vec::new();
            if scanning.get() {
                rows.push(caption("Scanning plug-in layouts").into_element());
            }
            match result.get() {
                Some(Err(error)) => rows.push(text(error).into_element()),
                Some(Ok(class)) => {
                    for mode in [Mode::Mono, Mode::MonoToStereo, Mode::Stereo, Mode::DualMono] {
                        let Some(layout) = layout(
                            &class.supported_audio_modes,
                            mode,
                            slot.instrument,
                            slot.locator.format,
                            class.ara.is_some(),
                        ) else {
                            continue;
                        };
                        let mut audio = slot.audio.clone();
                        audio.mode = mode;
                        audio.duplicate_mono_output = layout.duplicate_mono_output;
                        let change = change.clone();
                        rows.push(
                            action(label(mode), move || change(audio.clone())).into_element(),
                        );
                    }
                    for bus in sidechain_inputs(class, slot.locator.format) {
                        let current = slot
                            .audio
                            .buses
                            .iter()
                            .find(|b| b.input_port_key == bus.input_port_key)
                            .and_then(|b| b.source_channel_id.as_ref());
                        let name = current
                            .and_then(|id| sources.iter().find(|(s, _)| s == id))
                            .map(|(_, name)| name.clone())
                            .unwrap_or_else(|| message("None"));
                        rows.push(text(format!("{} · {}", bus.name, name)).into_element());
                        for (source, name) in std::iter::once((None, message("None")))
                            .chain(sources.iter().map(|(id, n)| (Some(id.clone()), n.clone())))
                        {
                            let audio = route_sidechain(&slot.audio, &bus, source);
                            let change = change.clone();
                            rows.push(action(name, move || change(audio.clone())).into_element());
                        }
                    }
                }
                None => {}
            }
            view().gap_1().child(rows)
        }))
}
