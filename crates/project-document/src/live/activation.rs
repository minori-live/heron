use super::{
    ChannelField, Field, FieldValue, LiveChannel, LiveDocument, LiveSend, ResolvedField,
    RigConfiguration, repository, rig,
};
use crate::{DocumentError, Result, catalog::query};
use heron_dsp_runtime::protocol::PluginLocator;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPlugin {
    pub id: String,
    pub channel: String,
    pub slot: u32,
    pub locator: PluginLocator,
    pub instrument: bool,
    pub audio: crate::plugin_audio::PluginAudio,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveActivation {
    pub revision: i64,
    pub config: RigConfiguration,
    pub channels: Vec<LiveChannel>,
    pub colors: BTreeMap<String, u32>,
    pub monitoring: std::collections::BTreeSet<String>,
    pub outputs: BTreeMap<String, Vec<u32>>,
    pub inputs: BTreeMap<String, Vec<u32>>,
    pub midi: BTreeMap<String, super::MidiRoute>,
    pub bindings: Vec<super::MidiBinding>,
    pub sends: Vec<LiveSend>,
    pub plugins: Vec<ResolvedPlugin>,
    pub fields: BTreeMap<Field, ResolvedField>,
}

impl LiveDocument {
    /// Resolve the complete audio candidate from one MVCC read snapshot.
    pub fn activation(&self, layer: &str) -> Result<LiveActivation> {
        let tx = self.working.db().read_transaction()?;
        repository::lineage(&tx, layer)?;
        let channels = rig::channels(&tx)?;
        let sends = rig::sends(&tx)?;
        let mut fields = BTreeMap::new();
        let mut monitoring = std::collections::BTreeSet::new();
        let mut outputs = BTreeMap::new();
        let mut inputs = BTreeMap::new();
        let mut midi = BTreeMap::new();
        let mut add = |field| -> Result<()> {
            if let Some(value) = repository::resolve(&tx, layer, &field)? {
                fields.insert(field, value);
            }
            Ok(())
        };
        for c in &channels {
            if rig::monitoring(&tx, &c.id)? {
                monitoring.insert(c.id.clone());
            }
            if c.kind == super::ChannelKind::Output {
                outputs.insert(c.id.clone(), rig::output_ports(&tx, &c.id)?);
            }
            if let Some(route) = rig::midi_route(&tx, &c.id)? {
                midi.insert(c.id.clone(), route);
            }
            inputs.insert(c.id.clone(), rig::inputs(&tx, &c.id)?);
            for field in [
                ChannelField::GainDb,
                ChannelField::Pan,
                ChannelField::Mute,
                ChannelField::Solo,
            ] {
                add(Field::Channel {
                    id: c.id.clone(),
                    field,
                })?;
            }
        }
        for s in &sends {
            add(Field::SendLevelDb { id: s.id.clone() })?;
            add(Field::SendEnabled { id: s.id.clone() })?;
        }
        let mut plugins = Vec::new();
        for row in query(
            tx.connection(),
            "SELECT p.id,p.channel,p.slot,p.locator,p.role,a.routing FROM live_plugin p LEFT JOIN plugin_audio a ON a.slot_id=p.id ORDER BY p.channel,p.slot",
            [],
        )? {
            let id = row[0]
                .to_text()
                .ok_or(DocumentError::InvalidDocument)?
                .to_owned();
            add(Field::PluginEnabled { id: id.clone() })?;
            add(Field::PluginState { id: id.clone() })?;
            plugins.push(ResolvedPlugin {
                audio: crate::plugin_audio::PluginAudio::decode(row[5].to_blob())?,
                instrument: match row[4].to_text() {
                    Some("instrument") => true,
                    Some("effect") => false,
                    _ => return Err(DocumentError::InvalidDocument),
                },
                id,
                channel: row[1]
                    .to_text()
                    .ok_or(DocumentError::InvalidDocument)?
                    .to_owned(),
                slot: u32::try_from(row[2].as_int().ok_or(DocumentError::InvalidDocument)?)
                    .map_err(|_| DocumentError::InvalidDocument)?,
                locator: rmp_serde::from_slice(
                    row[3].to_blob().ok_or(DocumentError::InvalidDocument)?,
                )
                .map_err(|_| DocumentError::InvalidDocument)?,
            });
        }
        for row in query(
            tx.connection(),
            "SELECT DISTINCT target FROM live_field",
            [],
        )? {
            let field =
                rmp_serde::from_slice(row[0].to_blob().ok_or(DocumentError::InvalidDocument)?)
                    .map_err(|_| DocumentError::InvalidDocument)?;
            if matches!(field, Field::PluginParameter { .. }) {
                add(field)?;
            }
        }
        Ok(LiveActivation {
            colors: rig::colors(&tx)?,
            revision: repository::revision(&tx)?,
            config: rig::configuration(&tx)?,
            channels,
            inputs,
            outputs,
            monitoring,
            midi,
            bindings: rig::bindings(&tx)?,
            sends,
            plugins,
            fields,
        })
    }
}

impl LiveActivation {
    pub fn scalar(&self, field: &Field) -> Result<f64> {
        match self.fields.get(field).map(|v| &v.value) {
            Some(FieldValue::Scalar(value)) => Ok(*value),
            _ => Err(DocumentError::InvalidDocument),
        }
    }
}
