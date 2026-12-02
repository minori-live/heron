use super::transforms::{BUILTINS, Profile, Shape};
use heron_dsp_runtime::protocol::{MidiControlEvent, MidiControlEventKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub bindings: Vec<Binding>,
    pub transform_profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub disabled_ports: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub id: String,
    pub address: Address,
    pub input: Input,
    pub target: Target,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform_profile_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub port_id: String,
    pub port_name: String,
    pub channel: u8,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub number: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Note,
    ControlChange,
}
impl Address {
    pub fn event(e: &MidiControlEvent) -> (Self, u8) {
        let (kind, number, value) = match e.kind {
            MidiControlEventKind::Note { number, value } => (Kind::Note, number, value),
            MidiControlEventKind::ControlChange { number, value } => {
                (Kind::ControlChange, number, value)
            }
        };
        (
            Self {
                port_id: e.port_id.clone(),
                port_name: e.port_name.clone(),
                channel: e.channel,
                kind,
                number,
            },
            value,
        )
    }
    pub fn matches(&self, other: &Self) -> bool {
        self.port_id == other.port_id
            && self.channel == other.channel
            && self.kind == other.kind
            && self.number == other.number
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Input {
    Note,
    Absolute,
    Relative { encoding: Encoding },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Encoding {
    #[serde(rename = "one-127")]
    One127,
    TwosComplement,
    BinaryOffset,
}
impl Encoding {
    pub fn delta(self, v: u8) -> i16 {
        if matches!(v, 0 | 64) {
            return 0;
        }
        match self {
            Self::One127 => match v {
                1 => 1,
                127 => -1,
                _ => 0,
            },
            Self::TwosComplement if v > 63 => i16::from(v) - 128,
            Self::TwosComplement => i16::from(v),
            Self::BinaryOffset => i16::from(v) - 64,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Target {
    Mixer {
        channel_index: u16,
        parameter: Parameter,
        #[serde(skip_serializing_if = "Option::is_none")]
        behavior: Option<Behavior>,
    },
    PluginParameter {
        control_alias: String,
        parameter_key: String,
    },
    ApplicationCommand {
        command: String,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Parameter {
    Gain,
    Pan,
    Mute,
    Solo,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Behavior {
    Toggle,
    Absolute,
}

impl Target {
    pub fn continuous(&self) -> bool {
        matches!(
            self,
            Self::PluginParameter { .. }
                | Self::Mixer {
                    parameter: Parameter::Gain | Parameter::Pan,
                    ..
                }
        )
    }
}
impl Preferences {
    pub fn profiles(&self) -> impl Iterator<Item = &Profile> {
        BUILTINS.iter().chain(&self.transform_profiles)
    }
    pub fn validate(&mut self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for profile in &mut self.transform_profiles {
            if profile.id.is_empty()
                || profile.name.is_empty()
                || BUILTINS.iter().any(|p| p.id == profile.id)
                || !ids.insert(profile.id.clone())
                || !profile.shape.validate()
            {
                return Err(format!("Invalid MIDI transform profile: {}", profile.id));
            }
        }
        ids.clear();
        for b in &self.bindings {
            let a = &b.address;
            let address_ok = !a.port_id.is_empty()
                && !a.port_name.is_empty()
                && a.channel < 16
                && a.number < 128;
            let mode_ok = match (a.kind, b.input) {
                (Kind::Note, Input::Note) => matches!(
                    &b.target,
                    Target::ApplicationCommand { .. }
                        | Target::Mixer {
                            behavior: Some(Behavior::Toggle),
                            ..
                        }
                ),
                (Kind::ControlChange, Input::Absolute) => true,
                (Kind::ControlChange, Input::Relative { .. }) => b.target.continuous(),
                _ => false,
            };
            let target_ok = match &b.target {
                Target::PluginParameter {
                    control_alias,
                    parameter_key,
                } => {
                    heron_project_document::studio_plugins::valid_alias(control_alias)
                        && !parameter_key.is_empty()
                }
                Target::Mixer {
                    channel_index,
                    behavior,
                    ..
                } => *channel_index < 4096 && behavior.is_some() != b.target.continuous(),
                Target::ApplicationCommand { command } => !command.is_empty(),
            };
            let profile = b
                .transform_profile_id
                .as_ref()
                .and_then(|id| self.profiles().find(|p| &p.id == id));
            let profile_ok = if b.target.continuous() {
                matches!(
                    (b.input, profile.map(|p| &p.shape)),
                    (Input::Absolute, Some(Shape::Absolute { .. }))
                        | (Input::Relative { .. }, Some(Shape::Relative { .. }))
                )
            } else {
                b.transform_profile_id.is_none()
            };
            if b.id.is_empty()
                || !ids.insert(b.id.clone())
                || !address_ok
                || !mode_ok
                || !profile_ok
                || !target_ok
            {
                return Err(format!("Invalid MIDI binding: {}", b.id));
            }
        }
        Ok(())
    }
}
