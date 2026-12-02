//! Project-owned processor layout and post-pan sidechain routing.
use crate::{
    DocumentError, Result,
    catalog::{query, text},
};
use heron_dsp_runtime::protocol::{
    LivePluginAuxInputBus, PluginAudioMode, PluginAuxInputConfiguration,
};
use heron_project_storage::StorageTransaction as Tx;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAudio {
    pub mode: PluginAudioMode,
    pub duplicate_mono_output: bool,
    pub buses: Vec<LivePluginAuxInputBus>,
}

impl PluginAudio {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
    pub fn processor_mode(&self) -> PluginAudioMode {
        if self.duplicate_mono_output {
            PluginAudioMode::Mono
        } else {
            self.mode
        }
    }
    pub fn active_inputs(&self) -> Vec<PluginAuxInputConfiguration> {
        self.buses
            .iter()
            .filter(|b| b.source_channel_id.is_some())
            .map(|b| PluginAuxInputConfiguration {
                input_port_key: b.input_port_key.clone(),
                channels: b.channels,
            })
            .collect()
    }
    pub(crate) fn bytes(&self) -> Result<Vec<u8>> {
        rmp_serde::to_vec(self).map_err(|_| DocumentError::InvalidCommand)
    }
    pub(crate) fn decode(bytes: Option<&[u8]>) -> Result<Self> {
        bytes.map_or_else(
            || Ok(Self::default()),
            |b| rmp_serde::from_slice(b).map_err(|_| DocumentError::InvalidDocument),
        )
    }
    pub(crate) fn validate(
        &self,
        tx: &Tx<'_>,
        live: bool,
        slot: &str,
        channel: &str,
        instrument: bool,
    ) -> Result<()> {
        if self.duplicate_mono_output && self.mode != PluginAudioMode::MonoToStereo
            || instrument
                && matches!(
                    self.mode,
                    PluginAudioMode::DualMono | PluginAudioMode::MonoToStereo
                )
        {
            return Err(DocumentError::InvalidCommand);
        }
        let mut ports = BTreeSet::new();
        let sql = if live {
            "SELECT id FROM live_channel WHERE kind IN ('audio','instrument','aux')"
        } else {
            "SELECT id FROM mixer_channel WHERE visible=1 AND kind IN ('audio','instrument','aux')"
        };
        let channels = query(tx.connection(), sql, [])?;
        let routes = connections(tx, live, Some(slot))?;
        for bus in &self.buses {
            if bus.input_port_key.is_empty()
                || !(1..=2).contains(&bus.channels)
                || !ports.insert(&bus.input_port_key)
            {
                return Err(DocumentError::InvalidCommand);
            }
            if let Some(source) = &bus.source_channel_id
                && (!channels.iter().any(|r| r[0].to_text() == Some(source))
                    || !routes.can_connect(source, channel))
            {
                return Err(DocumentError::InvalidCommand);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Connections(BTreeMap<String, Vec<String>>);
impl Connections {
    pub fn upstream(&self, mut pending: Vec<String>) -> BTreeSet<String> {
        let mut sources = BTreeSet::new();
        while let Some(source) = pending.pop() {
            if sources.insert(source.clone()) {
                pending.extend(
                    self.0
                        .iter()
                        .filter(|(_, targets)| targets.contains(&source))
                        .map(|(id, _)| id.clone()),
                );
            }
        }
        sources
    }
    pub fn add(&mut self, from: &str, to: &str) {
        self.0.entry(from.into()).or_default().push(to.into());
    }
    pub fn can_connect(&self, source: &str, target: &str) -> bool {
        let mut visited = BTreeSet::new();
        let mut next = vec![target];
        while let Some(id) = next.pop() {
            if id == source {
                return false;
            }
            if visited.insert(id)
                && let Some(outputs) = self.0.get(id)
            {
                next.extend(outputs.iter().map(String::as_str));
            }
        }
        true
    }
}

pub(crate) fn connections(tx: &Tx<'_>, live: bool, excluding: Option<&str>) -> Result<Connections> {
    let (routes, plugins) = if live {
        (
            "SELECT id,output FROM live_channel WHERE output IS NOT NULL UNION ALL SELECT source,destination FROM live_send",
            "SELECT p.id,p.channel,a.routing FROM plugin_audio a JOIN live_plugin p ON a.slot_id=p.id",
        )
    } else {
        (
            "SELECT id,output_id FROM mixer_channel WHERE visible=1 AND output_id IS NOT NULL UNION ALL SELECT source_id,target_id FROM mixer_send WHERE visible=1",
            "SELECT p.id,p.channel,a.routing FROM plugin_audio a JOIN studio_plugin p ON a.slot_id=p.id WHERE p.visible=1",
        )
    };
    let mut graph = Connections::default();
    for row in query(tx.connection(), routes, [])? {
        graph.add(
            row[0].to_text().ok_or(DocumentError::InvalidDocument)?,
            row[1].to_text().ok_or(DocumentError::InvalidDocument)?,
        );
    }
    for row in query(tx.connection(), plugins, [])? {
        if row[0].to_text() == excluding {
            continue;
        }
        let target = row[1].to_text().ok_or(DocumentError::InvalidDocument)?;
        for bus in PluginAudio::decode(row[2].to_blob())?.buses {
            if let Some(source) = bus.source_channel_id {
                graph.add(&source, target);
            }
        }
    }
    Ok(graph)
}

pub(crate) fn read(tx: &Tx<'_>, id: &str) -> Result<PluginAudio> {
    let rows = query(
        tx.connection(),
        "SELECT routing FROM plugin_audio WHERE slot_id=?1",
        [text(id)],
    )?;
    PluginAudio::decode(rows.first().and_then(|r| r[0].to_blob()))
}

pub(crate) const TABLE: &str =
    "CREATE TABLE IF NOT EXISTS plugin_audio(slot_id TEXT PRIMARY KEY, routing BLOB NOT NULL)";
