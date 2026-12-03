use super::types::{Field, FieldValue, LiveEdit, LiveLayer, ResolvedField};
use crate::catalog::{blob, query, text};
use crate::{DocumentError, Result};
use heron_dsp_runtime::protocol::PluginLocator;
use heron_project_storage::{ProjectStorage, StorageTransaction as Tx, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
mod hierarchy;
mod strip;

pub(super) fn open_schema(db: &mut ProjectStorage) -> Result<()> {
    let tx = db.read_transaction()?;
    let c = tx.connection();
    if query(
        c,
        "SELECT name FROM sqlite_schema WHERE type='table' AND name='live_document'",
        [],
    )?
    .is_empty()
    {
        return Err(DocumentError::WrongKind);
    }
    let version = only_number(&query(
        c,
        "SELECT format_version FROM live_document WHERE singleton=1",
        [],
    )?)?;
    if !(1..=4).contains(&version) {
        return Err(DocumentError::UnsupportedVersion(version));
    }
    revision(&tx)?;
    drop(tx);
    if version == 1 {
        let tx = db.schema_transaction()?;
        tx.connection().execute(crate::plugin_audio::TABLE)?;
        query(
            tx.connection(),
            "UPDATE live_document SET format_version=2 WHERE singleton=1",
            [],
        )?;
        tx.commit()?;
    }
    if version < 3 {
        let tx = db.schema_transaction()?;
        tx.connection().execute("CREATE TABLE IF NOT EXISTS live_monitor(channel TEXT PRIMARY KEY,enabled INTEGER NOT NULL)")?;
        tx.connection().execute(
            "CREATE TABLE IF NOT EXISTS live_output(channel TEXT PRIMARY KEY, ports BLOB NOT NULL)",
        )?;
        query(
            tx.connection(),
            "INSERT OR IGNORE INTO live_output VALUES('output-1-2',?1)",
            [blob(&encode(&[1_u32, 2])?)?],
        )?;
        query(
            tx.connection(),
            "UPDATE live_document SET format_version=3 WHERE singleton=1",
            [],
        )?;
        tx.commit()?;
    }
    if version < 4 {
        let tx = db.schema_transaction()?;
        tx.connection().execute("CREATE TABLE IF NOT EXISTS live_channel_color(channel TEXT PRIMARY KEY,rgb INTEGER NOT NULL CHECK(rgb BETWEEN 0 AND 16777215))")?;
        tx.connection()
            .execute("UPDATE live_document SET format_version=4 WHERE singleton=1")?;
        tx.commit()?;
    }
    Ok(())
}

pub(super) fn revision(tx: &Tx<'_>) -> Result<i64> {
    let rows = query(
        tx.connection(),
        "SELECT revision FROM live_document WHERE singleton=1 AND format_version IN (1,2,3,4) AND length(document_id)=16",
        [],
    )?;
    only_number(&rows)
}

fn only_number(rows: &[Vec<Value>]) -> Result<i64> {
    match rows {
        [row] => row
            .first()
            .and_then(Value::as_int)
            .ok_or(DocumentError::InvalidDocument),
        _ => Err(DocumentError::InvalidDocument),
    }
}

pub(super) fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    rmp_serde::to_vec(value).map_err(|_| DocumentError::InvalidCommand)
}

fn string(value: &Value) -> Result<String> {
    value
        .to_text()
        .map(str::to_owned)
        .ok_or(DocumentError::InvalidDocument)
}

pub(super) fn layers(tx: &Tx<'_>) -> Result<Vec<LiveLayer>> {
    query(
        tx.connection(),
        "SELECT id,parent,kind,name FROM live_layer ORDER BY rowid",
        [],
    )?
    .iter()
    .map(|r| match r.as_slice() {
        [id, parent, kind, name] => Ok(LiveLayer {
            id: string(id)?,
            parent: parent.to_text().map(str::to_owned),
            kind: string(kind)?,
            name: string(name)?,
        }),
        _ => Err(DocumentError::InvalidDocument),
    })
    .collect()
}

pub(super) fn lineage(tx: &Tx<'_>, id: &str) -> Result<Vec<String>> {
    let all = layers(tx)?;
    let mut current = all
        .iter()
        .find(|l| l.id == id)
        .ok_or(DocumentError::InvalidCommand)?;
    let mut result = Vec::with_capacity(3);
    for expected in match current.kind.as_str() {
        "patch" => &["patch", "set", "project"][..],
        "set" => &["set", "project"][..],
        "project" => &["project"][..],
        _ => return Err(DocumentError::InvalidDocument),
    } {
        if current.kind != *expected {
            return Err(DocumentError::InvalidDocument);
        }
        result.push(current.id.clone());
        match current.parent.as_ref() {
            Some(p) => {
                current = all
                    .iter()
                    .find(|l| l.id == *p)
                    .ok_or(DocumentError::InvalidDocument)?
            }
            None if current.id == "project" && current.kind == "project" => return Ok(result),
            None => return Err(DocumentError::InvalidDocument),
        }
    }
    Err(DocumentError::InvalidDocument)
}

#[derive(Serialize, Deserialize, Clone)]
enum Stored {
    Scalar(f64),
    State(i64),
}

#[derive(Serialize, Deserialize, Clone)]
enum Mutation {
    PluginAudio {
        id: String,
        audio: crate::plugin_audio::PluginAudio,
    },
    Rig(super::rig::RigChange),
    Layer {
        id: String,
        parent: String,
        name: String,
        kind: String,
    },
    RemoveLayer(String),
    Plugin {
        id: String,
        channel: String,
        slot: u32,
        locator: PluginLocator,
        instrument: bool,
    },
    RemovePlugin(String),
    Field {
        layer: String,
        field: Field,
        value: Option<Stored>,
    },
    PluginPosition {
        id: String,
        position: i64,
    },
    RenameLayer {
        id: String,
        name: String,
    },
    RestoreLayer {
        position: i64,
        id: String,
        parent: String,
        name: String,
        kind: String,
    },
}

fn read_field(tx: &Tx<'_>, layer: &str, field: &Field) -> Result<Option<Stored>> {
    let rows = query(
        tx.connection(),
        "SELECT scalar,state_oid FROM live_field WHERE layer=?1 AND target=?2",
        [text(layer), blob(&encode(field)?)?],
    )?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    match row.as_slice() {
        [v, Value::Null] if matches!(v, Value::Numeric(_)) => {
            Ok(Some(Stored::Scalar(v.as_float())))
        }
        [Value::Null, oid] => Ok(Some(Stored::State(
            oid.as_int().ok_or(DocumentError::InvalidDocument)?,
        ))),
        _ => Err(DocumentError::InvalidDocument),
    }
}

pub(super) fn check_target(tx: &Tx<'_>, field: &Field) -> Result<()> {
    match field {
        Field::Channel { id, .. } => super::rig::check_channel(tx, id),
        Field::SendLevelDb { id } | Field::SendEnabled { id } => super::rig::check_send(tx, id),
        Field::PluginEnabled { id }
        | Field::PluginParameter { id, .. }
        | Field::PluginState { id } => {
            if query(
                tx.connection(),
                "SELECT 1 FROM live_plugin WHERE id=?1",
                [text(id)],
            )?
            .is_empty()
            {
                Err(DocumentError::InvalidCommand)
            } else {
                Ok(())
            }
        }
    }
}

pub(super) fn resolve(tx: &Tx<'_>, layer: &str, field: &Field) -> Result<Option<ResolvedField>> {
    check_target(tx, field)?;
    for owner in lineage(tx, layer)? {
        if let Some(stored) = read_field(tx, &owner, field)? {
            let value = match stored {
                Stored::Scalar(v) => FieldValue::Scalar(v),
                Stored::State(oid) => {
                    let rows = query(tx.connection(), "SELECT lo_get(?1)", [Value::from_i64(oid)])?;
                    let state = rmp_serde::from_slice(
                        rows.first()
                            .and_then(|r| r.first())
                            .and_then(Value::to_blob)
                            .ok_or(DocumentError::InvalidDocument)?,
                    )
                    .map_err(|_| DocumentError::InvalidDocument)?;
                    let value = FieldValue::State(state);
                    field
                        .validate(&value)
                        .map_err(|_| DocumentError::InvalidDocument)?;
                    value
                }
            };
            return Ok(Some(ResolvedField { owner, value }));
        }
    }
    let fallback = match field {
        Field::Channel { .. } => 0.0,
        Field::SendLevelDb { .. } => -90.0,
        Field::PluginEnabled { .. } | Field::SendEnabled { .. } => 1.0,
        Field::PluginParameter { .. } | Field::PluginState { .. } => return Ok(None),
    };
    Ok(Some(ResolvedField {
        owner: "project".into(),
        value: FieldValue::Scalar(fallback),
    }))
}

fn write_value(tx: &Tx<'_>, field: &Field, value: &FieldValue) -> Result<Stored> {
    field.validate(value)?;
    match value {
        FieldValue::Scalar(n) => Ok(Stored::Scalar(*n)),
        FieldValue::State(envelope) => {
            let oid = only_number(&query(tx.connection(), "SELECT lo_create(0)", [])?)?;
            let fd = only_number(&query(
                tx.connection(),
                "SELECT lo_open(?1,131072)",
                [Value::from_i64(oid)],
            )?)?;
            for chunk in encode(envelope)?.chunks(1024 * 1024) {
                let n = only_number(&query(
                    tx.connection(),
                    "SELECT lowrite(?1,?2)",
                    [Value::from_i64(fd), blob(chunk)?],
                )?)?;
                if n != chunk.len() as i64 {
                    return Err(DocumentError::InvalidDocument);
                }
            }
            query(
                tx.connection(),
                "SELECT lo_close(?1)",
                [Value::from_i64(fd)],
            )?;
            Ok(Stored::State(oid))
        }
    }
}

fn compile(tx: &Tx<'_>, edit: &LiveEdit) -> Result<Vec<(Mutation, Mutation)>> {
    if let Some(changes) = hierarchy::compile(tx, edit)? {
        return Ok(changes);
    }
    if let Some(changes) = strip::compile(tx, edit)? {
        return Ok(changes);
    }
    let pair = match edit {
        LiveEdit::RemoveChannel { .. }
        | LiveEdit::RemovePlugin { .. }
        | LiveEdit::RemoveSend { .. }
        | LiveEdit::MovePlugin { .. } => return Err(DocumentError::InvalidCommand),
        LiveEdit::CopyLayer { .. }
        | LiveEdit::DeleteLayer { .. }
        | LiveEdit::RenameLayer { .. } => return Err(DocumentError::InvalidCommand),
        LiveEdit::Rig(edit) => {
            let (f, b) = super::rig::compile(tx, edit)?;
            Ok((Mutation::Rig(f), Mutation::Rig(b)))
        }
        LiveEdit::AddSet { id, name } | LiveEdit::AddPatch { id, name, .. } => {
            if id.trim().is_empty() || name.trim().is_empty() {
                return Err(DocumentError::InvalidCommand);
            }
            let (parent, kind) = match edit {
                LiveEdit::AddPatch { set, .. } => {
                    if lineage(tx, set)?.len() != 2 {
                        return Err(DocumentError::InvalidCommand);
                    }
                    (set.clone(), "patch")
                }
                _ => ("project".into(), "set"),
            };
            Ok((
                Mutation::Layer {
                    id: id.clone(),
                    parent,
                    name: name.clone(),
                    kind: kind.into(),
                },
                Mutation::RemoveLayer(id.clone()),
            ))
        }
        LiveEdit::ConfigurePlugin { id, audio } => {
            let rows = query(
                tx.connection(),
                "SELECT channel,role FROM live_plugin WHERE id=?1",
                [text(id)],
            )?;
            let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
            audio.validate(
                tx,
                true,
                id,
                row[0].to_text().ok_or(DocumentError::InvalidDocument)?,
                row[1].to_text() == Some("instrument"),
            )?;
            let change = |audio| Mutation::PluginAudio {
                id: id.clone(),
                audio,
            };
            Ok((
                change(audio.clone()),
                change(crate::plugin_audio::read(tx, id)?),
            ))
        }
        LiveEdit::AddPlugin {
            id,
            channel,
            slot,
            locator,
        } if !id.trim().is_empty()
            && !locator.native_id.trim().is_empty()
            && !locator.artifact_path.trim().is_empty() =>
        {
            super::rig::check_channel(tx, channel)?;
            Ok((
                Mutation::Plugin {
                    id: id.clone(),
                    channel: channel.clone(),
                    slot: *slot,
                    locator: locator.clone(),
                    instrument: false,
                },
                Mutation::RemovePlugin(id.clone()),
            ))
        }
        LiveEdit::AddPlugin { .. } => Err(DocumentError::InvalidCommand),
        LiveEdit::AddInstrument {
            id,
            channel,
            locator,
        } => {
            if id.trim().is_empty()
                || locator.native_id.trim().is_empty()
                || locator.artifact_path.trim().is_empty()
                || !super::rig::channels(tx)?
                    .iter()
                    .any(|c| c.id == *channel && c.kind == super::ChannelKind::Instrument)
            {
                return Err(DocumentError::InvalidCommand);
            }
            Ok((
                Mutation::Plugin {
                    id: id.clone(),
                    channel: channel.clone(),
                    slot: 0,
                    locator: locator.clone(),
                    instrument: true,
                },
                Mutation::RemovePlugin(id.clone()),
            ))
        }
        LiveEdit::SetField {
            layer,
            field,
            value,
        } => {
            lineage(tx, layer)?;
            check_target(tx, field)?;
            let old = read_field(tx, layer, field)?;
            let new = value
                .as_ref()
                .map(|v| write_value(tx, field, v))
                .transpose()?;
            let field_mutation = |value| Mutation::Field {
                layer: layer.clone(),
                field: field.clone(),
                value,
            };
            Ok((field_mutation(new), field_mutation(old)))
        }
    }?;
    Ok(vec![pair])
}

fn apply(tx: &Tx<'_>, mutation: &Mutation) -> Result<()> {
    let c = tx.connection();
    match mutation {
        Mutation::PluginPosition { id, position } => {
            query(
                c,
                "UPDATE live_plugin SET slot=?2 WHERE id=?1",
                [text(id), Value::from_i64(*position)],
            )?;
        }
        Mutation::RenameLayer { id, name } => {
            query(
                c,
                "UPDATE live_layer SET name=?2 WHERE id=?1",
                [text(id), text(name)],
            )?;
        }
        Mutation::RestoreLayer {
            position,
            id,
            parent,
            name,
            kind,
        } => {
            query(
                c,
                "INSERT INTO live_layer(rowid,id,parent,name,kind) VALUES(?1,?2,?3,?4,?5)",
                [
                    Value::from_i64(*position),
                    text(id),
                    text(parent),
                    text(name),
                    text(kind),
                ],
            )?;
        }
        Mutation::PluginAudio { id, audio } => {
            query(
                c,
                "INSERT OR REPLACE INTO plugin_audio(slot_id,routing) VALUES(?1,?2)",
                [text(id), blob(&audio.bytes()?)?],
            )?;
        }
        Mutation::Rig(change) => super::rig::apply(tx, change)?,
        Mutation::Layer {
            id,
            parent,
            name,
            kind,
        } => {
            query(
                c,
                "INSERT INTO live_layer(id,parent,name,kind) VALUES(?1,?2,?3,?4)",
                [text(id), text(parent), text(name), text(kind)],
            )?;
        }
        Mutation::RemoveLayer(id) => {
            query(c, "DELETE FROM live_layer WHERE id=?1", [text(id)])?;
        }
        Mutation::Plugin {
            id,
            channel,
            slot,
            locator,
            instrument,
        } => {
            query(
                c,
                "INSERT INTO live_plugin VALUES(?1,?2,?3,?4,?5)",
                [
                    text(id),
                    text(channel),
                    Value::from_i64(i64::from(*slot)),
                    blob(&encode(locator)?)?,
                    text(if *instrument { "instrument" } else { "effect" }),
                ],
            )?;
        }
        Mutation::RemovePlugin(id) => {
            query(c, "DELETE FROM plugin_audio WHERE slot_id=?1", [text(id)])?;
            query(c, "DELETE FROM live_plugin WHERE id=?1", [text(id)])?;
        }
        Mutation::Field {
            layer,
            field,
            value,
        } => {
            let key = encode(field)?;
            query(
                c,
                "DELETE FROM live_field WHERE layer=?1 AND target=?2",
                [text(layer), blob(&key)?],
            )?;
            if let Some(value) = value {
                let (scalar, oid) = match value {
                    Stored::Scalar(n) => (Value::from_f64(*n), Value::Null),
                    Stored::State(oid) => (Value::Null, Value::from_i64(*oid)),
                };
                query(
                    c,
                    "INSERT INTO live_field(layer,target,scalar,state_oid) VALUES(?1,?2,?3,?4)",
                    [text(layer), blob(&key)?, scalar, oid],
                )?;
            }
        }
    }
    Ok(())
}

fn receipt(tx: &Tx<'_>, operation: &str, expected: i64, request: &[u8]) -> Result<Option<i64>> {
    if operation.trim().is_empty() {
        return Err(DocumentError::InvalidCommand);
    }
    let rows = query(
        tx.connection(),
        "SELECT request,revision FROM live_receipt WHERE id=?1",
        [text(operation)],
    )?;
    if let Some(row) = rows.first() {
        if row[0].to_blob() != Some(request) {
            return Err(DocumentError::OperationMismatch);
        }
        return row[1]
            .as_int()
            .map(Some)
            .ok_or(DocumentError::InvalidDocument);
    }
    if revision(tx)? != expected {
        return Err(DocumentError::Conflict);
    }
    Ok(None)
}

fn commit(tx: Tx<'_>, operation: &str, expected: i64, request: &[u8]) -> Result<i64> {
    let next = expected
        .checked_add(1)
        .ok_or(DocumentError::InvalidCommand)?;
    query(
        tx.connection(),
        "UPDATE live_document SET revision=?1 WHERE singleton=1",
        [Value::from_i64(next)],
    )?;
    query(
        tx.connection(),
        "INSERT INTO live_receipt VALUES(?1,?2,?3)",
        [text(operation), blob(request)?, Value::from_i64(next)],
    )?;
    tx.commit()?;
    Ok(next)
}

pub(super) fn edit(
    db: &ProjectStorage,
    expected: i64,
    op: &str,
    edits: &[LiveEdit],
) -> Result<i64> {
    if edits.is_empty() {
        return Err(DocumentError::InvalidCommand);
    }
    let digest = Sha256::digest(encode(&("edit", expected, edits))?);
    let tx = db.transaction()?;
    if let Some(rev) = receipt(&tx, op, expected, &digest)? {
        return Ok(rev);
    }
    let mut forwards = Vec::new();
    let mut inverse = Vec::new();
    for edit in edits {
        for (new, old) in compile(&tx, edit)? {
            apply(&tx, &new)?;
            forwards.push(new);
            inverse.push(old);
        }
    }
    inverse.reverse();
    let next = expected
        .checked_add(1)
        .ok_or(DocumentError::InvalidCommand)?;
    let c = tx.connection();
    query(
        c,
        "DELETE FROM live_history_state WHERE revision IN (SELECT revision FROM live_history WHERE undone=1)",
        [],
    )?;
    query(c, "DELETE FROM live_history WHERE undone=1", [])?;
    query(
        c,
        "INSERT INTO live_history(revision,forward,inverse) VALUES(?1,?2,?3)",
        [
            Value::from_i64(next),
            blob(&encode(&forwards)?)?,
            blob(&encode(&inverse)?)?,
        ],
    )?;
    let oids = forwards
        .iter()
        .chain(&inverse)
        .filter_map(|m| match m {
            Mutation::Field {
                value: Some(Stored::State(oid)),
                ..
            } => Some(*oid),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    for oid in oids {
        query(
            c,
            "INSERT INTO live_history_state VALUES(?1,?2)",
            [Value::from_i64(next), Value::from_i64(oid)],
        )?;
    }
    let orphans = query(
        c,
        "SELECT oid FROM pg_largeobject_metadata WHERE oid NOT IN (SELECT state_oid FROM live_field WHERE state_oid IS NOT NULL) AND oid NOT IN (SELECT oid FROM live_history_state)",
        [],
    )?;
    for row in orphans {
        query(
            c,
            "SELECT lo_unlink(?1)",
            [Value::from_i64(
                row[0].as_int().ok_or(DocumentError::InvalidDocument)?,
            )],
        )?;
    }
    commit(tx, op, expected, &digest)
}

pub(super) fn history(db: &ProjectStorage, expected: i64, op: &str, redo: bool) -> Result<i64> {
    let digest = Sha256::digest(encode(&("history", expected, redo))?);
    let tx = db.transaction()?;
    if let Some(rev) = receipt(&tx, op, expected, &digest)? {
        return Ok(rev);
    }
    let sql = if redo {
        "SELECT revision,forward FROM live_history WHERE undone=1 ORDER BY revision LIMIT 1"
    } else {
        "SELECT revision,inverse FROM live_history WHERE undone=0 ORDER BY revision DESC LIMIT 1"
    };
    let rows = query(tx.connection(), sql, [])?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    let changes: Vec<Mutation> =
        rmp_serde::from_slice(row[1].to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?;
    for m in &changes {
        apply(&tx, m)?;
    }
    query(
        tx.connection(),
        "UPDATE live_history SET undone=?1 WHERE revision=?2",
        [
            Value::from_i64(i64::from(!redo)),
            Value::from_i64(row[0].as_int().ok_or(DocumentError::InvalidDocument)?),
        ],
    )?;
    commit(tx, op, expected, &digest)
}
