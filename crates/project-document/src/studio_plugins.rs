//! A slot owns immutable opaque envelope versions. Undo moves a metadata
//! reference, while the native binary envelope is materialized only on demand.
mod positioning;
use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{self, Operation, blob, query, text},
};
use heron_dsp_runtime::protocol::{
    BinaryPayload, PluginFormat, PluginLocator, PluginStateChunk, PluginStateEnvelope,
};
use heron_project_storage::{StorageTransaction as Tx, Value};
pub(super) use positioning::{restore_move, restore_pair};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const BLOCK: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSlot {
    pub id: String,
    pub channel: String,
    pub name: String,
    pub slot: u32,
    pub instrument: bool,
    pub locator: PluginLocator,
    pub builtin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ara_factory_class_id: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "crate::plugin_audio::PluginAudio::is_default"
    )]
    pub audio: crate::plugin_audio::PluginAudio,
}

// The first three fields are the original MessagePack PluginLocator tuple.
// An optional fourth field preserves class-specific ARA metadata in the slot.
#[derive(Serialize, Deserialize)]
struct StoredLocator(
    PluginFormat,
    String,
    String,
    #[serde(default, skip_serializing_if = "Option::is_none")] Option<String>,
);

#[cfg(test)]
#[test]
fn previous_three_field_locator_keeps_its_plain_vst3_encoding() {
    let locator = PluginLocator {
        format: PluginFormat::Vst3,
        artifact_path: "Heron Gain.vst3".into(),
        native_id: "46774F504DF84B4AC1F308AB88DD3677".into(),
    };
    let bytes = rmp_serde::to_vec(&locator).unwrap();
    let stored: StoredLocator = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(stored.0, locator.format);
    assert_eq!(stored.1, locator.artifact_path);
    assert_eq!(stored.2, locator.native_id);
    assert!(stored.3.is_none());
    assert_eq!(rmp_serde::to_vec(&stored).unwrap(), bytes);
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StudioPlugin {
    pub slot: PluginSlot,
    pub control_alias: Option<String>,
    pub enabled: bool,
    pub state_id: i64,
}
#[derive(Debug, Clone, Deserialize)]
pub enum PluginEdit {
    Add(PluginSlot),
    Remove(String),
    Replace {
        previous: String,
        slot: PluginSlot,
    },
    Swap {
        id: String,
        other: String,
    },
    Audio {
        id: String,
        audio: crate::plugin_audio::PluginAudio,
    },
    Alias {
        id: String,
        alias: String,
    },
    Enable {
        id: String,
        enabled: bool,
    },
    State {
        id: String,
        envelope: PluginStateEnvelope,
    },
    ControllerState {
        id: String,
        envelope: PluginStateEnvelope,
    },
}
pub const METRONOME_SLOT: &str = "heron-metronome-instrument";
pub(crate) fn initialize_metronome(
    c: &std::sync::Arc<heron_project_storage::Connection>,
) -> Result<()> {
    let builtin = "live.minori.heron.metronome";
    let locator = StoredLocator(
        PluginFormat::Vst3,
        "Heron Metronome.vst3".into(),
        "8CD16A11027ACC7FDF0C1419E86D1024".into(),
        None,
    );
    let bytes = rmp_serde::to_vec(&locator).map_err(|_| DocumentError::InvalidCommand)?;
    query(c,"INSERT OR IGNORE INTO studio_plugin(id,channel,name,slot,instrument,locator,builtin)
      SELECT ?1,'metronome','Heron Metronome',0,1,?2,?3 WHERE EXISTS(SELECT 1 FROM mixer_channel WHERE id='metronome' AND kind='instrument')
      AND NOT EXISTS(SELECT 1 FROM studio_plugin WHERE channel='metronome' AND instrument=1 AND visible=1)",[text(METRONOME_SLOT),blob(&bytes)?,text(builtin)])?;
    Ok(())
}
fn string(v: &Value) -> Result<String> {
    v.to_text()
        .map(str::to_owned)
        .ok_or(DocumentError::InvalidDocument)
}
fn u32_value(v: &Value) -> Result<u32> {
    u32::try_from(v.as_int().ok_or(DocumentError::InvalidDocument)?)
        .map_err(|_| DocumentError::InvalidDocument)
}
fn flag(v: &Value) -> Result<bool> {
    match v.as_int() {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => Err(DocumentError::InvalidDocument),
    }
}
fn num(n: i64) -> Value {
    Value::from_i64(n)
}
pub fn state_digest(envelope: &PluginStateEnvelope) -> Result<[u8; 32]> {
    if envelope.version != 1 {
        return Err(DocumentError::InvalidCommand);
    }
    let mut digest = Sha256::new();
    let mut keys = BTreeSet::new();
    for chunk in &envelope.chunks {
        if chunk.key.is_empty() || !keys.insert(&chunk.key) {
            return Err(DocumentError::InvalidCommand);
        }
        let bytes = chunk
            .bytes
            .as_inline()
            .ok_or(DocumentError::InvalidCommand)?;
        digest.update((chunk.key.len() as u64).to_le_bytes());
        digest.update(&chunk.key);
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    Ok(digest.finalize().into())
}

pub(crate) fn collect_retired(
    c: &std::sync::Arc<heron_project_storage::Connection>,
    rows: Vec<Vec<Value>>,
) -> Result<()> {
    let mut ids = BTreeSet::new();
    for value in rows.into_iter().flatten() {
        if let Some(id) = value.as_int()
            && id > 0
        {
            ids.insert(id);
        }
    }
    for id in ids {
        let live = query(
            c,
            "SELECT id FROM studio_plugin WHERE state_id=?1 LIMIT 1",
            [num(id)],
        )?;
        let history = query(
            c,
            "SELECT edit_revision FROM edit_history WHERE target_kind='plugin-state' AND (old_value=?1 OR new_value=?1) LIMIT 1",
            [num(id)],
        )?;
        if live.is_empty() && history.is_empty() {
            for row in query(
                c,
                "SELECT oid FROM studio_plugin_chunk WHERE state_id=?1",
                [num(id)],
            )? {
                query(c, "SELECT lo_unlink(?1)", [row[0].clone()])?;
            }
            query(
                c,
                "DELETE FROM studio_plugin_chunk WHERE state_id=?1",
                [num(id)],
            )?;
        }
    }
    Ok(())
}

impl StudioDocument {
    pub fn plugins(&self) -> Result<Vec<StudioPlugin>> {
        let tx = self.working.db().read_transaction()?;
        let rows = query(tx.connection(),
            "SELECT p.id,p.channel,p.name,p.slot,p.instrument,p.locator,p.builtin,p.state_id,p.enabled,a.alias,r.routing
             FROM studio_plugin p JOIN mixer_channel c ON c.id=p.channel LEFT JOIN studio_plugin_alias a ON a.slot_id=p.id LEFT JOIN plugin_audio r ON r.slot_id=p.id
             WHERE p.visible=1 AND c.visible=1 ORDER BY c.sort_order,p.instrument DESC,p.slot", [])?;
        rows.into_iter()
            .map(|row| {
                let [
                    id,
                    channel,
                    name,
                    slot,
                    instrument,
                    loc,
                    builtin,
                    state,
                    enabled,
                    alias,
                    routing,
                ] = row.as_slice()
                else {
                    return Err(DocumentError::InvalidDocument);
                };
                let bytes = loc.to_blob().ok_or(DocumentError::InvalidDocument)?;
                let StoredLocator(format, artifact_path, native_id, ara_factory_class_id) =
                    rmp_serde::from_slice(bytes).map_err(|_| DocumentError::InvalidDocument)?;
                Ok(StudioPlugin {
                    control_alias: alias.to_text().filter(|s| !s.is_empty()).map(str::to_owned),
                    slot: PluginSlot {
                        id: string(id)?,
                        channel: string(channel)?,
                        name: string(name)?,
                        slot: u32_value(slot)?,
                        instrument: flag(instrument)?,
                        locator: PluginLocator {
                            format,
                            artifact_path,
                            native_id,
                        },
                        builtin: builtin.to_text().map(str::to_owned),
                        ara_factory_class_id,
                        audio: crate::plugin_audio::PluginAudio::decode(routing.to_blob())?,
                    },
                    enabled: flag(enabled)?,
                    state_id: state.as_int().ok_or(DocumentError::InvalidDocument)?,
                })
            })
            .collect()
    }

    pub fn plugin_state(&self, id: &str, expected: i64) -> Result<PluginStateEnvelope> {
        let tx = self.working.db().read_transaction()?;
        let rows = query(
            tx.connection(),
            "SELECT p.state_id,s.revision FROM studio_plugin p JOIN studio s ON s.singleton=1 WHERE p.id=?1 AND p.visible=1",
            [text(id)],
        )?;
        let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
        if row[1].as_int() != Some(expected) {
            return Err(DocumentError::Conflict);
        }
        let state = row[0].as_int().ok_or(DocumentError::InvalidDocument)?;
        let mut chunks = Vec::new();
        for row in query(
            tx.connection(),
            "SELECT chunk_key,oid,size FROM studio_plugin_chunk WHERE state_id=?1 ORDER BY ordinal",
            [num(state)],
        )? {
            let len = usize::try_from(row[2].as_int().ok_or(DocumentError::InvalidDocument)?)
                .map_err(|_| DocumentError::InvalidDocument)?;
            let oid = row[1].as_int().ok_or(DocumentError::InvalidDocument)?;
            let mut bytes = Vec::new();
            for offset in (0..len).step_by(BLOCK) {
                let size = (len - offset).min(BLOCK);
                let blocks = query(
                    tx.connection(),
                    "SELECT lo_get(?1,?2,?3)",
                    [num(oid), num(offset as i64), num(size as i64)],
                )?;
                let block = blocks
                    .first()
                    .and_then(|r| r[0].to_blob())
                    .filter(|b| b.len() == size)
                    .ok_or(DocumentError::InvalidDocument)?;
                bytes.try_reserve(size).map_err(std::io::Error::other)?;
                bytes.extend_from_slice(block);
            }
            chunks.push(PluginStateChunk {
                key: string(&row[0])?,
                bytes: BinaryPayload::inline(bytes),
            });
        }
        Ok(PluginStateEnvelope { version: 1, chunks })
    }

    pub fn edit_plugin(
        &mut self,
        edit: &PluginEdit,
        expected: i64,
        operation: &str,
    ) -> Result<i64> {
        let digest = edit.digest(expected)?;
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            match catalog::operation(&tx, operation, expected, &digest)? {
                Operation::Replay(rev) => Ok(rev),
                Operation::Apply(rev) => {
                    edit.apply(&tx, rev)?;
                    catalog::commit(tx, operation, &digest, rev)
                }
            }
        })
    }
}

impl PluginSlot {
    pub(crate) fn insert(&self, tx: &Tx<'_>) -> Result<()> {
        let c = tx.connection();
        if self.id.trim().is_empty()
            || self.name.trim().is_empty()
            || self.locator.artifact_path.trim().is_empty()
            || self.locator.native_id.trim().is_empty()
            || self.ara_factory_class_id.as_ref().is_some_and(|id| {
                self.locator.format != PluginFormat::Vst3
                    || id.len() != 32
                    || !id.bytes().all(|b| b.is_ascii_hexdigit())
            })
            || self.instrument && self.slot != 0
        {
            return Err(DocumentError::InvalidCommand);
        }
        let ch = query(
            c,
            "SELECT kind FROM mixer_channel WHERE id=?1 AND visible=1",
            [text(&self.channel)],
        )?;
        let kind = ch
            .first()
            .and_then(|r| r[0].to_text())
            .ok_or(DocumentError::InvalidCommand)?;
        if self.instrument&&kind!="instrument"||!query(c,"SELECT id FROM studio_plugin WHERE channel=?1 AND slot=?2 AND instrument=?3 AND visible=1",[text(&self.channel),num(i64::from(self.slot)),num(i64::from(self.instrument))])?.is_empty(){return Err(DocumentError::InvalidCommand)}
        let locator = &self.locator;
        let loc = rmp_serde::to_vec(&StoredLocator(
            locator.format,
            locator.artifact_path.clone(),
            locator.native_id.clone(),
            self.ara_factory_class_id.clone(),
        ))
        .map_err(|_| DocumentError::InvalidCommand)?;
        query(
            c,
            "INSERT INTO studio_plugin(id,channel,name,slot,instrument,locator,builtin) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            [
                text(&self.id),
                text(&self.channel),
                text(&self.name),
                num(i64::from(self.slot)),
                num(i64::from(self.instrument)),
                blob(&loc)?,
                self.builtin.as_deref().map(text).unwrap_or(Value::Null),
            ],
        )?;
        if !self.audio.is_default() {
            self.audio
                .validate(tx, false, &self.id, &self.channel, self.instrument)?;
            query(
                c,
                "INSERT INTO plugin_audio(slot_id,routing) VALUES(?1,?2)",
                [text(&self.id), blob(&self.audio.bytes()?)?],
            )?;
        }
        Ok(())
    }
}
impl PluginEdit {
    fn digest(&self, expected: i64) -> Result<[u8; 32]> {
        Ok(match self {
            Self::Audio { id, audio } => catalog::request_digest(
                b"plugin-audio",
                expected,
                &[id.as_bytes(), &audio.bytes()?],
            ),
            Self::Add(slot) => catalog::request_digest(
                b"plugin-add",
                expected,
                &[&rmp_serde::to_vec(slot).map_err(|_| DocumentError::InvalidCommand)?],
            ),
            Self::Replace { previous, slot } => catalog::request_digest(
                b"plugin-replace",
                expected,
                &[
                    previous.as_bytes(),
                    &rmp_serde::to_vec(slot).map_err(|_| DocumentError::InvalidCommand)?,
                ],
            ),
            Self::Swap { id, other } => catalog::request_digest(
                b"plugin-swap",
                expected,
                &[id.as_bytes(), other.as_bytes()],
            ),
            Self::Remove(id) => {
                catalog::request_digest(b"plugin-remove", expected, &[id.as_bytes()])
            }
            Self::Alias { id, alias } => catalog::request_digest(
                b"plugin-alias",
                expected,
                &[id.as_bytes(), alias.as_bytes()],
            ),
            Self::Enable { id, enabled } => catalog::request_digest(
                b"plugin-enabled",
                expected,
                &[id.as_bytes(), &[u8::from(*enabled)]],
            ),
            Self::State { id, envelope } | Self::ControllerState { id, envelope } => {
                catalog::request_digest(
                    if matches!(self, Self::State { .. }) {
                        b"plugin-state"
                    } else {
                        b"plugin-controller-state"
                    },
                    expected,
                    &[id.as_bytes(), &state_digest(envelope)?],
                )
            }
        })
    }
    fn apply(&self, tx: &Tx<'_>, rev: i64) -> Result<()> {
        let c = tx.connection();
        if matches!(self,Self::Remove(id) | Self::Replace{previous:id,..} if id==METRONOME_SLOT) {
            return Err(DocumentError::InvalidCommand);
        }
        if let Self::Swap { id, other } = self {
            return positioning::swap(c, rev, id, other);
        }
        if let Self::Add(slot) | Self::Replace { slot, .. } = self {
            let previous = if let Self::Replace { previous, .. } = self {
                positioning::hide_replaced(c, previous, slot)?;
                Some(previous)
            } else {
                None
            };
            slot.insert(tx)?;
            if let Some(old) = previous {
                return catalog::record_values(
                    c,
                    rev,
                    "plugin-replace",
                    &slot.id,
                    text(old),
                    text(old),
                );
            }
            return catalog::record_values(c, rev, "plugin-slot", &slot.id, num(0), num(1));
        }
        let id = match self {
            Self::Remove(id)
            | Self::Audio { id, .. }
            | Self::Alias { id, .. }
            | Self::Enable { id, .. }
            | Self::State { id, .. }
            | Self::ControllerState { id, .. } => id,
            Self::Add(_) | Self::Replace { .. } | Self::Swap { .. } => unreachable!(),
        };
        let rows = query(
            c,
            "SELECT enabled,state_id,channel,instrument FROM studio_plugin WHERE visible=1 AND id=?1",
            [text(id)],
        )?;
        let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
        let (kind, column, old, new) = match self {
            Self::Audio { audio, .. } => {
                audio.validate(tx, false, id, &string(&row[2])?, flag(&row[3])?)?;
                let old = crate::plugin_audio::read(tx, id)?.bytes()?;
                let new = audio.bytes()?;
                catalog::record_values(c, rev, "plugin-audio", id, blob(&old)?, blob(&new)?)?;
                query(
                    c,
                    "INSERT OR REPLACE INTO plugin_audio(slot_id,routing) VALUES(?1,?2)",
                    [text(id), blob(&new)?],
                )?;
                return Ok(());
            }
            Self::Alias { alias, .. } => {
                if !alias.is_empty() && (!valid_alias(alias) || !query(c,
                    "SELECT a.slot_id FROM studio_plugin_alias a JOIN studio_plugin p ON p.id=a.slot_id WHERE p.visible=1 AND a.slot_id<>?1 AND a.alias=?2",
                    [text(id),text(alias)])?.is_empty()) {
                    return Err(DocumentError::InvalidCommand);
                }
                let rows = query(
                    c,
                    "SELECT alias FROM studio_plugin_alias WHERE slot_id=?1",
                    [text(id)],
                )?;
                let old = rows.first().and_then(|r| r[0].to_text()).unwrap_or("");
                catalog::record_values(c, rev, "plugin-alias", id, text(old), text(alias))?;
                query(
                    c,
                    "INSERT OR REPLACE INTO studio_plugin_alias(slot_id,alias) VALUES (?1,?2)",
                    [text(id), text(alias)],
                )?;
                return Ok(());
            }
            Self::Remove(_) => ("plugin-slot", "visible", 1, 0),
            Self::Enable { enabled, .. } => (
                "plugin-enabled",
                "enabled",
                i64::from(flag(&row[0])?),
                i64::from(*enabled),
            ),
            Self::State { envelope, .. } | Self::ControllerState { envelope, .. } => {
                for (ordinal, chunk) in envelope.chunks.iter().enumerate() {
                    let bytes = chunk
                        .bytes
                        .as_inline()
                        .ok_or(DocumentError::InvalidCommand)?;
                    let oid = query(c, "SELECT lo_create(0)", [])?
                        .first()
                        .and_then(|r| r[0].as_int())
                        .ok_or(DocumentError::InvalidDocument)?;
                    for (part, data) in bytes.chunks(BLOCK).enumerate() {
                        query(
                            c,
                            "SELECT lo_put(?1,?2,?3)",
                            [num(oid), num((part * BLOCK) as i64), blob(data)?],
                        )?;
                    }
                    query(
                        c,
                        "INSERT INTO studio_plugin_chunk VALUES(?1,?2,?3,?4,?5)",
                        [
                            num(rev),
                            num(ordinal as i64),
                            text(&chunk.key),
                            num(oid),
                            num(bytes.len() as i64),
                        ],
                    )?;
                }
                (
                    "plugin-state",
                    "state_id",
                    row[1].as_int().ok_or(DocumentError::InvalidDocument)?,
                    rev,
                )
            }
            Self::Add(_) | Self::Replace { .. } | Self::Swap { .. } => unreachable!(),
        };
        let hardware = matches!(self, Self::ControllerState { .. });
        if !hardware {
            catalog::record_values(c, rev, kind, id, num(old), num(new))?;
        }
        query(
            c,
            &format!("UPDATE studio_plugin SET {column}=?1 WHERE id=?2"),
            [num(new), text(id)],
        )?;
        if hardware {
            collect_retired(c, vec![vec![num(old)]])?;
        }
        Ok(())
    }
}

pub fn valid_alias(alias: &str) -> bool {
    let alnum = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !alias.is_empty()
        && alias.len() <= 64
        && alnum(alias.as_bytes()[0])
        && alias
            .bytes()
            .all(|c| alnum(c) || matches!(c, b'.' | b'_' | b'-'))
}
