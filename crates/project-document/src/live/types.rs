use crate::{DocumentError, Result};
use heron_dsp_runtime::protocol::{PluginLocator, PluginStateEnvelope};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveLayer {
    pub id: String,
    pub parent: Option<String>,
    pub kind: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ChannelField {
    GainDb,
    Pan,
    Mute,
    Solo,
}

#[derive(Debug, Clone, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Field {
    Channel { id: String, field: ChannelField },
    PluginEnabled { id: String },
    PluginParameter { id: String, key: String },
    PluginState { id: String },
    SendLevelDb { id: String },
    SendEnabled { id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FieldValue {
    Scalar(f64),
    State(PluginStateEnvelope),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedField {
    pub owner: String,
    pub value: FieldValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LiveEdit {
    ConfigurePlugin {
        id: String,
        audio: crate::plugin_audio::PluginAudio,
    },
    Rig(super::rig::RigEdit),
    AddSet {
        id: String,
        name: String,
    },
    AddPatch {
        id: String,
        set: String,
        name: String,
    },
    AddPlugin {
        id: String,
        channel: String,
        slot: u32,
        locator: PluginLocator,
    },
    AddInstrument {
        id: String,
        channel: String,
        locator: PluginLocator,
    },
    /// None removes only this layer's override.
    SetField {
        layer: String,
        field: Field,
        value: Option<FieldValue>,
    },
    RenameLayer {
        id: String,
        name: String,
    },
    CopyLayer {
        source: String,
        id: String,
        name: String,
        parent: String,
        /// Stable destination IDs for the child patches of a copied Set.
        patches: std::collections::BTreeMap<String, String>,
    },
    DeleteLayer {
        id: String,
    },
    RemoveChannel {
        id: String,
    },
    RemoveSend {
        id: String,
    },
    RemovePlugin {
        id: String,
    },
    MovePlugin {
        id: String,
        other: String,
    },
}

impl Field {
    pub(super) fn validate(&self, value: &FieldValue) -> Result<()> {
        let valid = match (self, value) {
            (
                Self::Channel {
                    field: ChannelField::GainDb,
                    ..
                }
                | Self::SendLevelDb { .. },
                FieldValue::Scalar(n),
            ) => (-90.0..=12.0).contains(n),
            (
                Self::Channel {
                    field: ChannelField::Pan,
                    ..
                },
                FieldValue::Scalar(n),
            ) => (-1.0..=1.0).contains(n),
            (
                Self::Channel {
                    field: ChannelField::Solo | ChannelField::Mute,
                    ..
                }
                | Self::PluginEnabled { .. }
                | Self::SendEnabled { .. },
                FieldValue::Scalar(n),
            ) => *n == 0.0 || *n == 1.0,
            (Self::PluginParameter { key, .. }, FieldValue::Scalar(n)) => {
                !key.is_empty() && n.is_finite()
            }
            (Self::PluginState { .. }, FieldValue::State(state)) => {
                let mut keys = std::collections::BTreeSet::new();
                state.version == 1
                    && state.chunks.iter().all(|c| {
                        !c.key.is_empty() && keys.insert(&c.key) && c.bytes.as_inline().is_some()
                    })
            }
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(DocumentError::InvalidCommand)
        }
    }
}
