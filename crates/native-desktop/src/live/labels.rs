use crate::i18n::message;
use heron_project_document::live::{ChannelField, Field, LiveActivation, LiveLayer};

pub(super) fn layer(layer: &LiveLayer) -> String {
    if layer.id == "project" {
        message("Project")
    } else {
        layer.name.clone()
    }
}

pub(super) fn channel<'a>(rig: &'a LiveActivation, id: &'a str) -> &'a str {
    rig.channels
        .iter()
        .find(|c| c.id == id)
        .map_or(id, |c| c.name.as_str())
}

pub(super) fn field(rig: &LiveActivation, field: &Field) -> String {
    match field {
        Field::Channel { id, field } => {
            let label = match field {
                ChannelField::GainDb => "Gain",
                ChannelField::Pan => "Pan",
                ChannelField::Mute => "Mute",
                ChannelField::Solo => "Solo",
            };
            format!("{} · {}", channel(rig, id), message(label))
        }
        Field::PluginEnabled { id }
        | Field::PluginParameter { id, .. }
        | Field::PluginState { id } => {
            let slot = rig
                .plugins
                .iter()
                .find(|p| p.id == *id)
                .map(|p| {
                    format!(
                        "{} · {}",
                        channel(rig, &p.channel),
                        message("Slot {number}")
                            .replace("{number}", &(u64::from(p.slot) + 1).to_string())
                    )
                })
                .unwrap_or_else(|| id.clone());
            let parameter = match field {
                Field::PluginParameter { key, .. } => key.clone(),
                Field::PluginState { .. } => message("Plug-in state"),
                _ => message("Enabled"),
            };
            format!("{slot} · {parameter}")
        }
        Field::SendLevelDb { id } | Field::SendEnabled { id } => {
            let send = rig
                .sends
                .iter()
                .find(|s| s.id == *id)
                .map(|s| {
                    format!(
                        "{} → {}",
                        channel(rig, &s.source),
                        channel(rig, &s.destination)
                    )
                })
                .unwrap_or_else(|| id.clone());
            let label = if matches!(field, Field::SendEnabled { .. }) {
                "Enabled"
            } else {
                "Send dB"
            };
            format!("{send} · {}", message(label))
        }
    }
}
