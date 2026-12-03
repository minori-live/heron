use std::{
    io::{Read, Seek},
    num::NonZeroUsize,
    sync::Arc,
};

use heron_project_container::{Extent, ProjectWriter};
use heron_project_storage::{Connection, ProjectStorage, StorageTransaction, Value};
use sha2::{Digest, Sha256};

use crate::{DocumentError, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub gain_db: f64,
    pub kind: String,
    pub output_id: Option<String>,
    pub input_bus: Option<u16>,
    pub bus_stereo: bool,
    pub pan: f64,
    pub muted: bool,
    pub soloed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// Hash of the original encoded source, shared by all its placements.
    pub id: String,
    pub name: String,
    pub media_oid: u32,
    pub sample_rate: u32,
    pub channels: u16,
    pub frame_count: u64,
    pub extent: Extent,
}

pub(crate) fn text(value: &str) -> Value {
    Value::from_text(value.to_owned())
}

pub(crate) fn blob(value: &[u8]) -> Result<Value> {
    Value::from_slice(value).map_err(|err| std::io::Error::other(err).into())
}

pub(crate) fn query(
    conn: &Arc<Connection>,
    sql: &str,
    values: impl IntoIterator<Item = Value>,
) -> Result<Vec<Vec<Value>>> {
    let mut stmt = conn.prepare(sql)?;
    for (position, value) in values.into_iter().enumerate() {
        stmt.bind_at(
            NonZeroUsize::new(position + 1).expect("one-based parameter"),
            value,
        )?;
    }
    Ok(stmt.run_collect_rows()?)
}

fn number(value: &Value) -> Result<f64> {
    match value {
        Value::Numeric(_) if value.as_float().is_finite() => Ok(value.as_float()),
        _ => Err(DocumentError::InvalidDocument),
    }
}

fn revision_of(tx: &StorageTransaction<'_>) -> Result<i64> {
    let rows = query(
        tx.connection(),
        "SELECT format_version,revision FROM studio WHERE singleton=1 AND length(document_id)=16",
        [],
    )?;
    match rows.as_slice() {
        [row] => {
            let version = row[0].as_int().ok_or(DocumentError::InvalidDocument)?;
            if !(1..=9).contains(&version) {
                return Err(DocumentError::UnsupportedVersion(version));
            }
            row[1]
                .as_int()
                .filter(|n| *n >= 0)
                .ok_or(DocumentError::InvalidDocument)
        }
        _ => Err(DocumentError::InvalidDocument),
    }
}

pub fn initialize(db: &mut ProjectStorage) -> Result<()> {
    let tx = db.schema_transaction()?;
    tx.connection().execute(include_str!("studio.sql"))?;
    tx.connection()
        .execute(include_str!("studio_plugins.sql"))?;
    tx.connection().execute(include_str!("midi.sql"))?;
    tx.connection().execute(include_str!("arrangement.sql"))?;
    tx.connection().execute(include_str!("track_order.sql"))?;
    crate::studio_plugins::initialize_metronome(tx.connection())?;
    Ok(tx.commit()?)
}

pub(super) fn upgrade(db: &mut ProjectStorage) -> Result<()> {
    let tx = db.read_transaction()?;
    let version = query(
        tx.connection(),
        "SELECT format_version FROM studio WHERE singleton=1",
        [],
    )?;
    let version = version
        .first()
        .and_then(|row| row.first())
        .and_then(Value::as_int)
        .ok_or(DocumentError::InvalidDocument)?;
    match version {
        9 => return Ok(()),
        1..=8 => {}
        other => return Err(DocumentError::UnsupportedVersion(other)),
    }
    let columns = query(tx.connection(), "PRAGMA table_info(mixer_channel)", [])?;
    if ![
        "id",
        "kind",
        "sort_order",
        "input_bus",
        "output_id",
        "visible",
        "gain_db",
        "muted",
        "soloed",
        "pan",
    ]
    .iter()
    .all(|name| {
        columns
            .iter()
            .any(|row| row.get(1).and_then(Value::to_text) == Some(*name))
    }) {
        return Err(DocumentError::UnsupportedVersion(1));
    }
    drop(tx);
    let schema = db.schema_transaction()?;
    let conn = schema.connection();
    if version < 8 {
        conn.execute(include_str!("studio_plugins.sql"))?;
        conn.execute(include_str!("midi.sql"))?;
        conn.execute("DROP VIEW IF EXISTS studio_signal_edges; DROP VIEW IF EXISTS studio_signal_routes; DROP VIEW IF EXISTS studio_bus_inputs")?;
        conn.execute(include_str!("arrangement.sql"))?;
        crate::studio_plugins::initialize_metronome(conn)?;
    }
    conn.execute(include_str!("track_order.sql"))?;
    conn.execute("UPDATE studio SET format_version=9 WHERE singleton=1")?;
    Ok(schema.commit()?)
}

pub fn validate(db: &ProjectStorage) -> Result<()> {
    revision(db)?;
    Ok(())
}

pub fn revision(db: &ProjectStorage) -> Result<i64> {
    revision_of(&db.read_transaction()?)
}

pub fn channels(db: &ProjectStorage) -> Result<Vec<Channel>> {
    let tx = db.read_transaction()?;
    query(tx.connection(), "SELECT c.id,c.name,c.gain_db,c.kind,CASE WHEN l.first_lane IS NOT NULL THEN 'bus:'||CAST(l.first_lane AS TEXT) WHEN di.id IS NOT NULL THEN 'bus:'||CAST(d.input_bus AS TEXT) ELSE c.output_id END,c.pan,c.muted,c.soloed,COALESCE(b.first_lane,c.input_bus),COALESCE(b.stereo,1) FROM mixer_channel c LEFT JOIN mixer_route_lane l ON l.kind='channel-output' AND l.id=c.id LEFT JOIN mixer_bus_input b ON b.id=c.id LEFT JOIN mixer_channel d ON d.id=c.output_id LEFT JOIN mixer_bus_input di ON di.id=d.id WHERE c.visible=1 ORDER BY c.sort_order", [])?
        .iter().map(|row| match row.as_slice() {
            [id, name, gain, kind, output, pan, muted, soloed,bus,width] => Ok(Channel {
                id: id.to_text().ok_or(DocumentError::InvalidDocument)?.to_owned(),
                name: name.to_text().ok_or(DocumentError::InvalidDocument)?.to_owned(),
                gain_db: number(gain)?,
                kind: kind.to_text().ok_or(DocumentError::InvalidDocument)?.to_owned(),
                output_id: output.to_text().map(str::to_owned),
                input_bus:bus.as_int().map(u16::try_from).transpose().map_err(|_|DocumentError::InvalidDocument)?,
                bus_stereo:width.as_int().ok_or(DocumentError::InvalidDocument)?!=0,
                pan: number(pan)?,
                muted: muted.as_int().ok_or(DocumentError::InvalidDocument)? != 0,
                soloed: soloed.as_int().ok_or(DocumentError::InvalidDocument)? != 0,
            }),
            _ => Err(DocumentError::InvalidDocument),
        }).collect()
}

pub(super) fn asset(tx: &StorageTransaction<'_>, row: &[Value]) -> Result<Asset> {
    let [id, name, oid, digest, rate, channels, frames] = row else {
        return Err(DocumentError::InvalidDocument);
    };
    let media_oid = oid
        .as_int()
        .and_then(|i| u32::try_from(i).ok())
        .ok_or(DocumentError::InvalidDocument)?;
    let (offset, length) = tx
        .contiguous_extent(media_oid)?
        .ok_or(DocumentError::FragmentedMedia)?;
    Ok(Asset {
        id: id
            .to_text()
            .ok_or(DocumentError::InvalidDocument)?
            .to_owned(),
        name: name
            .to_text()
            .ok_or(DocumentError::InvalidDocument)?
            .to_owned(),
        media_oid,
        sample_rate: rate
            .as_int()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or(DocumentError::InvalidDocument)?,
        channels: channels
            .as_int()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| (1..=2).contains(n))
            .ok_or(DocumentError::InvalidDocument)?,
        frame_count: frames
            .as_int()
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or(DocumentError::InvalidDocument)?,
        extent: Extent {
            offset,
            length,
            digest: digest
                .to_blob()
                .and_then(|b| b.try_into().ok())
                .ok_or(DocumentError::InvalidDocument)?,
        },
    })
}

pub fn assets(db: &ProjectStorage) -> Result<Vec<Asset>> {
    let tx = db.read_transaction()?;
    query(tx.connection(), "SELECT id,name,media_oid,media_digest,sample_rate,channels,frame_count FROM asset WHERE visible=1 ORDER BY id", [])?
        .iter().map(|row| asset(&tx, row)).collect()
}

pub fn retained_audio_extents(db: &ProjectStorage) -> Result<Vec<Extent>> {
    let tx = db.read_transaction()?;
    query(
        tx.connection(),
        "SELECT id,name,media_oid,media_digest,sample_rate,channels,frame_count FROM asset",
        [],
    )?
    .iter()
    .map(|row| Ok(asset(&tx, row)?.extent))
    .collect()
}

pub(crate) fn has_asset(db: &ProjectStorage, source: [u8; 32]) -> Result<bool> {
    let tx = db.read_transaction()?;
    Ok(!query(
        tx.connection(),
        "SELECT id FROM asset WHERE id=?1",
        [text(&hex::encode(source))],
    )?
    .is_empty())
}

pub fn receipt(db: &ProjectStorage, id: &str) -> Result<Option<i64>> {
    let tx = db.read_transaction()?;
    let rows = query(
        tx.connection(),
        "SELECT revision FROM document_operation WHERE id=?1",
        [text(id)],
    )?;
    rows.first()
        .map(|r| {
            r.first()
                .and_then(Value::as_int)
                .ok_or(DocumentError::InvalidDocument)
        })
        .transpose()
}

pub(crate) fn request_digest(kind: &[u8], expected: i64, fields: &[&[u8]]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(kind);
    digest.update(expected.to_le_bytes());
    for field in fields {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field);
    }
    digest.finalize().into()
}

pub(crate) enum Operation {
    Replay(i64),
    Apply(i64),
}

pub(crate) fn operation(
    tx: &StorageTransaction<'_>,
    id: &str,
    expected: i64,
    digest: &[u8; 32],
) -> Result<Operation> {
    if id.is_empty() {
        return Err(DocumentError::InvalidCommand);
    }
    let rows = query(
        tx.connection(),
        "SELECT request,revision FROM document_operation WHERE id=?1",
        [text(id)],
    )?;
    if let Some(row) = rows.first() {
        if row[0].to_blob() != Some(digest) {
            return Err(DocumentError::OperationMismatch);
        }
        return Ok(Operation::Replay(
            row[1].as_int().ok_or(DocumentError::InvalidDocument)?,
        ));
    }
    if expected != revision_of(tx)? {
        return Err(DocumentError::Conflict);
    }
    Ok(Operation::Apply(
        expected
            .checked_add(1)
            .ok_or(DocumentError::InvalidDocument)?,
    ))
}

pub(crate) fn commit(
    tx: StorageTransaction<'_>,
    id: &str,
    digest: &[u8; 32],
    revision: i64,
) -> Result<i64> {
    query(
        tx.connection(),
        "UPDATE studio SET revision=?1 WHERE singleton=1",
        [Value::from_i64(revision)],
    )?;
    query(
        tx.connection(),
        "INSERT INTO document_operation(id,request,revision) VALUES (?1,?2,?3)",
        [text(id), blob(digest)?, Value::from_i64(revision)],
    )?;
    tx.commit()?;
    Ok(revision)
}

pub fn set_gain(db: &ProjectStorage, id: &str, gain: f64, expected: i64, op: &str) -> Result<i64> {
    if !(-90.0..=12.0).contains(&gain) {
        return Err(DocumentError::InvalidCommand);
    }
    let digest = request_digest(b"gain", expected, &[id.as_bytes(), &gain.to_le_bytes()]);
    let tx = db.transaction()?;
    let revision = match operation(&tx, op, expected, &digest)? {
        Operation::Replay(revision) => return Ok(revision),
        Operation::Apply(revision) => revision,
    };
    let conn = tx.connection();
    let row = query(
        conn,
        "SELECT gain_db FROM mixer_channel WHERE id=?1 AND visible=1",
        [text(id)],
    )?;
    let old = row
        .first()
        .and_then(|r| r.first())
        .ok_or(DocumentError::InvalidCommand)?;
    record(conn, revision, "gain", id, number(old)?, gain)?;
    query(
        conn,
        "UPDATE mixer_channel SET gain_db=?1 WHERE id=?2",
        [Value::from_f64(gain), text(id)],
    )?;
    commit(tx, op, &digest, revision)
}

pub(crate) fn record(
    conn: &Arc<Connection>,
    revision: i64,
    kind: &str,
    target: &str,
    old: f64,
    new: f64,
) -> Result<()> {
    record_values(
        conn,
        revision,
        kind,
        target,
        Value::from_f64(old),
        Value::from_f64(new),
    )
}

pub(crate) fn record_values(
    conn: &Arc<Connection>,
    revision: i64,
    kind: &str,
    target: &str,
    old: Value,
    new: Value,
) -> Result<()> {
    let retired = query(
        conn,
        "SELECT old_value,new_value FROM edit_history WHERE undone=1 AND target_kind='plugin-state'",
        [],
    )?;
    conn.execute("DELETE FROM edit_history WHERE undone=1")?;
    query(
        conn,
        "INSERT INTO edit_history(edit_revision,target_kind,target_id,old_value,new_value) VALUES (?1,?2,?3,?4,?5)",
        [
            Value::from_i64(revision),
            text(kind),
            text(target),
            old,
            new,
        ],
    )?;
    crate::studio_plugins::collect_retired(conn, retired)
}

fn apply_history_value(
    conn: &Arc<Connection>,
    kind: &Value,
    id: &Value,
    value: &Value,
    redo: bool,
) -> Result<()> {
    match kind.to_text() {
        Some("musical-edit") => {
            query(
                conn,
                "UPDATE mixer_channel SET visible=?1 WHERE id IN (SELECT channel_id FROM midi_import_channel WHERE edit_id=?2)",
                [value.clone(), id.clone()],
            )?;
        }
        Some("project-end") => {
            query(
                conn,
                "UPDATE studio_timeline SET end_tick=?1 WHERE singleton=1",
                [value.clone()],
            )?;
            return Ok(());
        }
        Some("track-order") => return crate::workspace::restore_order(conn, value),
        Some("arrangement-order") => return crate::track_order::restore(conn, value),
        Some("channel-output") => {
            return crate::mixer_routes::restore(conn, crate::RouteOwner::Channel, id, value);
        }
        Some("strip-color" | "strip-hardware") => {
            return crate::mixer_settings::restore(conn, kind, id, value);
        }
        Some("send-route") => {
            return crate::mixer_routes::restore(conn, crate::RouteOwner::Send, id, value);
        }
        _ => {}
    }
    if kind.to_text() == Some("plugin-move") {
        return crate::studio_plugins::restore_move(conn, value);
    }
    if matches!(kind.to_text(), Some("plugin-swap" | "plugin-replace")) {
        return crate::studio_plugins::restore_pair(conn, kind, id, value, redo);
    }
    if kind.to_text() == Some("aux-input") {
        return crate::mixer_lanes::restore_input(conn, id, value);
    }
    if kind.to_text() == Some("remove-channel") {
        return crate::mixer_settings::restore_removed(conn, id, value, redo);
    }
    if kind.to_text() == Some("audio-split") {
        return crate::regions::restore_split(conn, id, value, redo);
    }
    let sql = match kind.to_text() {
        Some("gain") => "UPDATE mixer_channel SET gain_db=?1 WHERE id=?2",
        Some("channel") => "UPDATE mixer_channel SET visible=?1 WHERE id=?2",
        Some("channel-name") => "UPDATE mixer_channel SET name=?1 WHERE id=?2",
        Some("workspace-note") => {
            "INSERT OR REPLACE INTO workspace_note(content,scope) VALUES(?1,?2)"
        }
        Some("hide-midi-clip") => {
            "INSERT OR REPLACE INTO midi_clip_hidden(hidden,clip_id) VALUES(?1,?2)"
        }
        Some("pan") => "UPDATE mixer_channel SET pan=?1 WHERE id=?2",
        Some("muted") => "UPDATE mixer_channel SET muted=?1 WHERE id=?2",
        Some("soloed") => "UPDATE mixer_channel SET soloed=?1 WHERE id=?2",
        Some("route") => "UPDATE mixer_channel SET output_id=?1 WHERE id=?2",
        Some("asset") => "UPDATE asset SET visible=?1 WHERE id=?2",
        Some("input") => "INSERT OR REPLACE INTO track_input(settings,channel_id) VALUES (?1,?2)",
        Some("freeze") => "INSERT OR REPLACE INTO track_freeze(settings,channel_id) VALUES (?1,?2)",
        Some("clip") => "UPDATE audio_clip SET visible=?1 WHERE id=?2",
        Some("audio-region") => {
            "INSERT OR REPLACE INTO audio_clip_region(settings,clip_id) VALUES (?1,?2)"
        }
        Some("send") => "UPDATE mixer_send SET visible=?1 WHERE id=?2",
        Some("send-settings") => "UPDATE mixer_send SET settings=?1 WHERE id=?2",
        Some("musical-edit") => "UPDATE musical_edit SET visible=?1 WHERE id=?2",
        Some("plugin-slot") => "UPDATE studio_plugin SET visible=?1 WHERE id=?2",
        Some("plugin-enabled") => "UPDATE studio_plugin SET enabled=?1 WHERE id=?2",
        Some("plugin-audio") => {
            "INSERT OR REPLACE INTO plugin_audio(routing,slot_id) VALUES(?1,?2)"
        }
        Some("plugin-alias") => {
            "INSERT OR REPLACE INTO studio_plugin_alias(alias,slot_id) VALUES (?1,?2)"
        }
        Some("plugin-state") => "UPDATE studio_plugin SET state_id=?1 WHERE id=?2",
        _ => return Err(DocumentError::InvalidDocument),
    };
    query(
        conn,
        sql,
        [
            value.clone(),
            text(id.to_text().ok_or(DocumentError::InvalidDocument)?),
        ],
    )?;
    Ok(())
}

pub fn history(db: &ProjectStorage, redo: bool, expected: i64, op: &str) -> Result<i64> {
    let digest = request_digest(if redo { b"redo" } else { b"undo" }, expected, &[]);
    let tx = db.transaction()?;
    let revision = match operation(&tx, op, expected, &digest)? {
        Operation::Replay(revision) => return Ok(revision),
        Operation::Apply(revision) => revision,
    };
    let sql = if redo {
        "SELECT edit_revision,target_kind,target_id,new_value FROM edit_history WHERE undone=1 ORDER BY edit_revision ASC LIMIT 1"
    } else {
        "SELECT edit_revision,target_kind,target_id,old_value FROM edit_history WHERE undone=0 ORDER BY edit_revision DESC LIMIT 1"
    };
    let rows = query(tx.connection(), sql, [])?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    let [edit, kind, id, value] = row.as_slice() else {
        return Err(DocumentError::InvalidDocument);
    };
    apply_history_value(tx.connection(), kind, id, value, redo)?;
    query(
        tx.connection(),
        "UPDATE edit_history SET undone=?1 WHERE edit_revision=?2",
        [
            Value::from_i64(i64::from(!redo)),
            Value::from_i64(edit.as_int().ok_or(DocumentError::InvalidDocument)?),
        ],
    )?;
    commit(tx, op, &digest, revision)
}

pub(super) struct ImportRequest<'a> {
    pub freeze: Option<&'a crate::freeze::FreezeSource>,
    pub source: [u8; 32],
    pub name: &'a str,
    pub expected: i64,
    pub op: &'a str,
    pub control: &'a crate::audio_import::ImportControl,
}

pub(super) fn import(
    db: &ProjectStorage,
    writer: &mut ProjectWriter,
    mut bytes: impl Read + Seek,
    ImportRequest {
        freeze,
        source,
        name,
        expected,
        op,
        control,
    }: ImportRequest<'_>,
) -> Result<Asset> {
    control.check()?;
    if name.is_empty() {
        return Err(DocumentError::InvalidCommand);
    }
    let id = hex::encode(source);
    let digest = if let Some(freeze) = freeze {
        let key = rmp_serde::to_vec(freeze).map_err(|_| DocumentError::InvalidCommand)?;
        request_digest(b"freeze", expected, &[&source, &key])
    } else {
        request_digest(b"import", expected, &[&source, name.as_bytes()])
    };
    let tx = db.transaction()?;
    let op_state = operation(&tx, op, expected, &digest)?;
    let rows = query(
        tx.connection(),
        "SELECT id,name,media_oid,media_digest,sample_rate,channels,frame_count FROM asset WHERE id=?1",
        [text(&id)],
    )?;
    let result = if let Some(row) = rows.first() {
        if let Operation::Apply(revision) = op_state
            && freeze.is_none()
        {
            let hidden = query(
                tx.connection(),
                "SELECT id FROM asset WHERE id=?1 AND visible=0",
                [text(&id)],
            )?;
            if !hidden.is_empty() {
                query(
                    tx.connection(),
                    "UPDATE asset SET visible=1 WHERE id=?1",
                    [text(&id)],
                )?;
                record(tx.connection(), revision, "asset", &id, 0.0, 1.0)?;
            }
        }
        asset(&tx, row)?
    } else {
        let Operation::Apply(revision) = op_state else {
            return Err(DocumentError::InvalidDocument);
        };
        let file_length = bytes.seek(std::io::SeekFrom::End(0))?;
        bytes.rewind()?;
        let mut reader =
            bwavfile::WaveReader::new(&mut bytes).map_err(|_| DocumentError::InvalidCommand)?;
        let fmt = reader.format().map_err(|_| DocumentError::InvalidCommand)?;
        let supported = matches!(
            (fmt.common_format(), fmt.bits_per_sample),
            (bwavfile::CommonFormat::IntegerPCM, 16 | 24)
                | (bwavfile::CommonFormat::IeeeFloatPCM, 32)
        );
        if !(1..=2).contains(&fmt.channel_count)
            || !supported
            || fmt.sample_rate == 0
            || fmt.block_alignment != fmt.channel_count * (fmt.bits_per_sample / 8)
        {
            return Err(DocumentError::InvalidCommand);
        }
        let frame_count = reader
            .frame_length()
            .map_err(|_| DocumentError::InvalidCommand)?;
        let data_start = reader
            .audio_frame_reader()
            .map_err(|_| DocumentError::InvalidCommand)?
            .into_inner()
            .stream_position()?;
        if frame_count == 0
            || frame_count
                .checked_mul(u64::from(fmt.block_alignment))
                .and_then(|n| data_start.checked_add(n))
                .is_none_or(|end| end > file_length)
        {
            return Err(DocumentError::InvalidCommand);
        }
        bytes.rewind()?;
        let result = writer.append_media(control.reader(bytes));
        control.check()?;
        let extent = result?;
        if extent.length == 0 {
            return Err(DocumentError::InvalidCommand);
        }
        writer.sync_media()?;
        let media_oid = tx.create_extent(extent.offset, extent.length)?;
        query(
            tx.connection(),
            "INSERT INTO asset(id,name,media_oid,media_digest,sample_rate,channels,frame_count,visible) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            [
                text(&id),
                text(name),
                Value::from_i64(media_oid.into()),
                blob(&extent.digest)?,
                Value::from_i64(fmt.sample_rate.into()),
                Value::from_i64(fmt.channel_count.into()),
                Value::from_i64(
                    frame_count
                        .try_into()
                        .map_err(|_| DocumentError::InvalidCommand)?,
                ),
                Value::from_i64(i64::from(freeze.is_none())),
            ],
        )?;
        if freeze.is_none() {
            record(tx.connection(), revision, "asset", &id, 0.0, 1.0)?;
        }
        Asset {
            id,
            name: name.to_owned(),
            media_oid,
            extent,
            sample_rate: fmt.sample_rate,
            channels: fmt.channel_count,
            frame_count,
        }
    };
    if let Operation::Apply(revision) = op_state {
        if let Some(source) = freeze {
            crate::freeze::publish(&tx, revision, &source.channel, Some((source, &result)))?;
        }
        control.commit()?;
        commit(tx, op, &digest, revision)?;
    }
    Ok(result)
}

pub fn place(
    db: &ProjectStorage,
    asset_id: &str,
    channel_id: &str,
    start_frame: i64,
    expected: i64,
    op: &str,
) -> Result<i64> {
    if start_frame < 0 {
        return Err(DocumentError::InvalidCommand);
    }
    let digest = request_digest(
        b"place",
        expected,
        &[
            asset_id.as_bytes(),
            channel_id.as_bytes(),
            &start_frame.to_le_bytes(),
        ],
    );
    let tx = db.transaction()?;
    let revision = match operation(&tx, op, expected, &digest)? {
        Operation::Replay(n) => return Ok(n),
        Operation::Apply(n) => n,
    };
    let valid = query(
        tx.connection(),
        "SELECT 1 FROM asset,mixer_channel WHERE asset.id=?1 AND asset.visible=1 AND mixer_channel.id=?2 AND mixer_channel.kind='audio' AND mixer_channel.visible=1",
        [text(asset_id), text(channel_id)],
    )?;
    if valid.is_empty() {
        return Err(DocumentError::InvalidCommand);
    }
    query(
        tx.connection(),
        "INSERT INTO audio_clip(id,asset_id,channel_id,start_frame) VALUES (?1,?2,?3,?4)",
        [
            text(op),
            text(asset_id),
            text(channel_id),
            Value::from_i64(start_frame),
        ],
    )?;
    record(tx.connection(), revision, "clip", op, 0.0, 1.0)?;
    commit(tx, op, &digest, revision)
}
