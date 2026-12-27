use crate::audio::AudioSession;
use heron_dsp_runtime::protocol::*;
use heron_project_document::live::{
    ChannelField, ChannelKind, Field, FieldValue, LiveActivation, SendTap,
};
use std::collections::BTreeMap;

pub(super) async fn start(audio: &AudioSession, config: AudioEngineConfig) -> Result<u32, String> {
    match audio
        .request(ControlCommand::StartAudioEngine { config })
        .await?
    {
        ControlResult::AudioRuntime { runtime } if runtime.state == "running" => runtime
            .sample_rate
            .ok_or_else(|| "The audio driver did not return a sample rate".into()),
        _ => Err("The selected audio device did not start".into()),
    }
}

pub(super) async fn stop(audio: &AudioSession) -> Result<(), String> {
    match audio.request(ControlCommand::StopAudioEngine).await? {
        ControlResult::Accepted => Ok(()),
        ControlResult::AudioRuntime { runtime } if runtime.state == "stopped" => Ok(()),
        _ => Err("The audio device did not confirm stop".into()),
    }
}

pub(super) async fn silence(
    audio: &AudioSession,
    rig: &LiveActivation,
    project: String,
    operation: String,
) -> Result<(), String> {
    let mut g = graph(rig, rig.config.sample_rate)?;
    g.sends.clear();
    for channel in &mut g.channels {
        channel.muted = true;
        channel.input_monitoring = false;
        channel.midi_input_port_id = None;
        channel.midi_input_port_name = None;
        channel.midi_input_channel = None;
    }
    crate::arrangement::deploy_graph(audio, g, project, operation).await
}

pub(super) async fn check_devices(
    audio: &AudioSession,
    rig: &LiveActivation,
    config: &AudioEngineConfig,
) -> Result<(), String> {
    let ControlResult::AudioDevices { devices } = audio
        .request(ControlCommand::ListAudioDevices {
            backend: config.backend.clone(),
        })
        .await?
    else {
        return Err("Could not verify audio devices".into());
    };
    let input = devices
        .inputs
        .iter()
        .find(|d| d.id == config.input_device_id)
        .ok_or("The show's input device is unavailable")?;
    let output = devices
        .outputs
        .iter()
        .find(|d| d.id == config.output_device_id)
        .ok_or("The show's output device is unavailable")?;
    if input
        .channel_count
        .is_some_and(|capacity| rig.inputs.values().flatten().any(|n| *n > capacity))
        || output
            .channel_count
            .is_some_and(|n| rig.outputs.values().flatten().any(|port| *port > n))
    {
        return Err("The show's channels exceed the selected audio device's channel count".into());
    }
    Ok(())
}

pub(super) async fn release(
    audio: &AudioSession,
    ids: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let keys: Vec<_> = ids.keys().cloned().collect();
    for key in keys {
        if !matches!(
            audio
                .request(ControlCommand::UnloadPlugin {
                    instance_id: ids[&key].clone()
                })
                .await?,
            ControlResult::Accepted
        ) {
            return Err("Plug-in did not confirm release".into());
        }
        ids.remove(&key);
    }
    Ok(())
}

pub(super) fn graph(rig: &LiveActivation, rate: u32) -> Result<LiveMixerGraph, String> {
    let scalar = |f: Field| rig.scalar(&f).map_err(|e| e.to_string());
    let aux: BTreeMap<_, _> = rig
        .channels
        .iter()
        .filter(|c| c.kind == ChannelKind::Aux)
        .enumerate()
        .map(|(i, c)| (&c.id, 1 + 2 * i as u32))
        .collect();
    let route = |id: Option<&String>| match id.and_then(|id| aux.get(id)) {
        Some(bus) => (None, Some(*bus), Some(CompiledGraphSignalWidth::Stereo)),
        None => (id.cloned(), None, None),
    };
    let mut channels = Vec::new();
    for c in &rig.channels {
        let id = &c.id;
        let f = |field| {
            scalar(Field::Channel {
                id: id.clone(),
                field,
            })
        };
        let hardware_inputs = rig.inputs.get(id).cloned().unwrap_or_default();
        let route_midi = rig.midi.get(id);
        if let Some(midi) = route_midi
            && !rig.config.enabled_midi_devices.contains(&midi.port_id)
        {
            return Err(
                crate::i18n::message("Enable {port} for this show's instrument route")
                    .replace("{port}", &midi.port_name),
            );
        }
        let monitored =
            rig.monitoring.contains(id) && (!hardware_inputs.is_empty() || route_midi.is_some());
        let (input_source, inputs) = if let Some(bus) = aux.get(id) {
            (Some("bus".into()), vec![*bus, *bus + 1])
        } else {
            (
                (!hardware_inputs.is_empty()).then(|| "hardware".into()),
                hardware_inputs,
            )
        };
        let (output_channel_id, output_bus, output_format) = route(c.output.as_ref());
        channels.push(LiveMixerChannel {
            id: id.clone(),
            name: c.name.clone(),
            kind: match c.kind {
                ChannelKind::Audio => "audio",
                ChannelKind::Instrument => "instrument",
                ChannelKind::Aux => "aux",
                ChannelKind::Master => "master",
                ChannelKind::Output => "output",
            }
            .into(),
            color: String::new(),
            system_role: None,
            gain_db: f(ChannelField::GainDb)?,
            pan: f(ChannelField::Pan)?,
            muted: f(ChannelField::Mute)? != 0.0,
            soloed: f(ChannelField::Solo)? != 0.0,
            output_channel_id,
            output_bus,
            output_format,
            record_armed: false,
            input_monitoring: monitored,
            midi_input_port_id: route_midi.map(|r| r.port_id.clone()),
            midi_input_port_name: route_midi.map(|r| r.port_name.clone()),
            midi_input_channel: route_midi.and_then(|r| r.channel),
            input_source,
            input_channels: inputs,
            application_capture: None,
            hardware_output_channels: rig.outputs.get(id).cloned().unwrap_or_default(),
        });
    }
    let mut sends = Vec::new();
    for s in &rig.sends {
        let (target_channel_id, target_bus, target_format) = route(Some(&s.destination));
        sends.push(LiveMixerSend {
            id: s.id.clone(),
            source_channel_id: s.source.clone(),
            target_channel_id,
            target_bus,
            target_format,
            enabled: scalar(Field::SendEnabled { id: s.id.clone() })? != 0.0,
            tap: match s.tap {
                SendTap::Pre => LiveMixerSendTap::Pre,
                SendTap::Post => LiveMixerSendTap::Post,
                SendTap::PostPan => LiveMixerSendTap::PostPan,
            },
            level_db: scalar(Field::SendLevelDb { id: s.id.clone() })?,
        });
    }
    Ok(LiveMixerGraph {
        sample_rate: rate,
        project_end_tick: 61_440,
        latency_policy: Default::default(),
        channels,
        sends,
        plugins: vec![],
        clips: vec![],
        midi_clips: vec![],
        tempo_events: vec![TempoEvent {
            tick: 0,
            beats_per_minute: 120.0,
        }],
        time_signature_events: vec![TimeSignatureEvent {
            tick: 0,
            numerator: 4,
            denominator: 4,
        }],
    })
}

pub(super) async fn deploy(
    audio: &AudioSession,
    rig: &LiveActivation,
    rate: u32,
    project: String,
    operation: String,
    ids: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let mut graph = graph(rig, rate)?;
    for (i, p) in rig.plugins.iter().enumerate() {
        let instance_id = format!("{operation}-{i}");
        let role = if p.instrument { "instrument" } else { "effect" };
        let (latency_samples, tail_samples) = load_slot(audio, rig, p, &instance_id, rate).await?;
        ids.insert(p.id.clone(), instance_id.clone());
        apply_parameters(audio, rig, &p.id, &instance_id).await?;
        graph.plugins.push(LivePluginInstance {
            instance_id,
            instance_generation: 1,
            channel_id: p.channel.clone(),
            role: role.into(),
            slot_order: p.slot,
            audio_mode: p.audio.mode,
            duplicate_mono_output: p.audio.duplicate_mono_output,
            enabled: rig
                .scalar(&Field::PluginEnabled { id: p.id.clone() })
                .map_err(|e| e.to_string())?
                != 0.0,
            aux_input_buses: p.audio.buses.clone(),
            latency_samples,
            tail_samples,
        });
    }
    crate::arrangement::deploy_live_graph(audio, graph, project, operation).await
}

pub(super) async fn load_slot(
    audio: &AudioSession,
    rig: &LiveActivation,
    p: &heron_project_document::live::ResolvedPlugin,
    instance: &str,
    rate: u32,
) -> Result<(u32, Option<u32>), String> {
    let state = match rig
        .fields
        .get(&Field::PluginState { id: p.id.clone() })
        .map(|f| &f.value)
    {
        Some(FieldValue::State(e)) => e.clone(),
        None => PluginStateEnvelope {
            version: 1,
            chunks: vec![],
        },
        _ => return Err("Invalid plug-in envelope".into()),
    };
    let locator = if let Some(id) = p.locator.artifact_path.strip_prefix("builtin:") {
        crate::builtin::resolve(id, &p.locator, p.instrument)?
    } else {
        p.locator.clone()
    };
    crate::plugin_instance::load(
        audio,
        instance,
        crate::plugin_instance::Load {
            locator,
            instrument: p.instrument,
            state,
            rate,
            ara_factory_class_id: None,
            routing: &p.audio,
        },
    )
    .await
}

pub(super) async fn apply_parameters(
    audio: &AudioSession,
    rig: &LiveActivation,
    slot: &str,
    instance: &str,
) -> Result<(), String> {
    for (field, baseline) in &rig.fields {
        if let (Field::PluginParameter { id, key }, FieldValue::Scalar(n)) =
            (field, &baseline.value)
            && id == slot
        {
            set_parameter(audio, instance, key, *n).await?;
        }
    }
    Ok(())
}

async fn set_parameter(
    audio: &AudioSession,
    instance_id: &str,
    key: &str,
    value: f64,
) -> Result<(), String> {
    let reply = audio
        .request(ControlCommand::SetPluginParameter {
            instance_id: instance_id.into(),
            parameter_key: key.into(),
            value,
            gesture: ParameterGesture::Perform,
        })
        .await?;
    if matches!(reply, ControlResult::Accepted) {
        Ok(())
    } else {
        Err("Plug-in did not accept its parameter".into())
    }
}

pub(super) async fn preview(
    audio: &AudioSession,
    ids: &BTreeMap<String, String>,
    field: &Field,
    n: f64,
) -> Result<(), String> {
    let (target, id, param) = match field {
        Field::Channel { id, field } => (
            "channel",
            id,
            match field {
                ChannelField::GainDb => "gainDb",
                ChannelField::Pan => "pan",
                ChannelField::Mute => "muted",
                ChannelField::Solo => "soloed",
            },
        ),
        Field::SendEnabled { id } => ("send", id, "enabled"),
        Field::SendLevelDb { id } => ("send", id, "levelDb"),
        Field::PluginEnabled { id } => (
            "plugin",
            ids.get(id).ok_or("Plug-in is inactive")?,
            "enabled",
        ),
        Field::PluginParameter { id, key } => {
            return set_parameter(audio, ids.get(id).ok_or("Plug-in is inactive")?, key, n).await;
        }
        Field::PluginState { .. } => {
            return Err("Opaque state is captured from its native instance".into());
        }
    };
    match audio
        .request(ControlCommand::PreviewMixerParameter {
            preview: MixerParameterPreview {
                target: target.into(),
                id: id.clone(),
                parameter: param.into(),
                value: n,
            },
        })
        .await?
    {
        ControlResult::Accepted => Ok(()),
        _ => Err("Mixer did not accept this edit".into()),
    }
}
