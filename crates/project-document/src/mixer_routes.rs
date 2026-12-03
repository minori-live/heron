use super::{
    DocumentError, Result, StudioDocument, StudioSend,
    catalog::{blob, query, record_values, text},
};
use heron_project_storage::{Connection, StorageTransaction, Value};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RouteFormats {
    pub outputs: BTreeMap<String, bool>,
    pub sends: BTreeMap<String, bool>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RouteOwner {
    Channel,
    Send,
}

impl RouteOwner {
    fn tag(self) -> &'static str {
        match self {
            Self::Channel => "channel-output",
            Self::Send => "send-route",
        }
    }
}

impl StudioDocument {
    pub fn route_formats(&self) -> Result<RouteFormats> {
        let tx = self.working.db().read_transaction()?;
        let mut formats = RouteFormats::default();
        for row in query(
            tx.connection(),
            "SELECT kind,id,stereo FROM mixer_route_format",
            [],
        )? {
            let target = match row[0].to_text() {
                Some("channel-output") => &mut formats.outputs,
                Some("send-route") => &mut formats.sends,
                _ => return Err(DocumentError::InvalidDocument),
            };
            target.insert(
                row[1]
                    .to_text()
                    .ok_or(DocumentError::InvalidDocument)?
                    .into(),
                row[2].as_int().ok_or(DocumentError::InvalidDocument)? != 0,
            );
        }
        Ok(formats)
    }
    pub fn route_mixer(
        &mut self,
        owner: RouteOwner,
        id: &str,
        target: &str,
        stereo: bool,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.mixer_edit(
            owner.tag(),
            &[id.as_bytes(), target.as_bytes(), &[u8::from(stereo)]],
            expected,
            op,
            |tx, rev| apply_route(tx, rev, owner, id, target, Some(stereo)),
        )
    }
    pub fn add_routed_send(
        &mut self,
        send: &StudioSend,
        stereo: bool,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.insert_send(send, Some(stereo), expected, op)
    }
}
pub(super) fn validate_target(
    tx: &StorageTransaction<'_>,
    source: &str,
    target: &str,
    stereo: bool,
) -> Result<()> {
    let graph = crate::plugin_audio::connections(tx, false, None)?;
    if crate::mixer_lanes::consumers(tx.connection(), target, stereo)?
        .iter()
        .any(|dest| !graph.can_connect(source, dest))
    {
        return Err(DocumentError::InvalidCommand);
    }
    Ok(())
}
pub(super) fn unique_send(
    c: &Arc<Connection>,
    source: &str,
    id: &str,
    target: &str,
    stereo: bool,
) -> Result<()> {
    let lane = match crate::bus_lane(target) {
        Some(lane) => Some(i64::from(lane)),
        None => query(
            c,
            "SELECT input_bus FROM mixer_channel WHERE id=?1",
            [text(target)],
        )?
        .first()
        .and_then(|r| r[0].as_int()),
    };
    if !query(c,"SELECT 1 FROM studio_signal_routes WHERE kind='send-route' AND source=?1 AND id!=?2 AND stereo=?3 AND ((?4 IS NOT NULL AND lane=?4) OR (?4 IS NULL AND lane IS NULL AND target=?5)) LIMIT 1",[text(source),text(id),Value::from_i64(i64::from(stereo)),lane.map_or(Value::Null,Value::from_i64),text(target)])?.is_empty(){return Err(DocumentError::InvalidCommand)}
    Ok(())
}

pub(super) fn restore(
    c: &Arc<Connection>,
    owner: RouteOwner,
    id: &Value,
    settings: &Value,
) -> Result<()> {
    let (target, stereo): (String, Option<bool>) =
        rmp_serde::from_slice(settings.to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?;
    let sql = match owner {
        RouteOwner::Channel => "UPDATE mixer_channel SET output_id=?1 WHERE id=?2",
        RouteOwner::Send => "UPDATE mixer_send SET target_id=?1 WHERE id=?2",
    };
    let stored = crate::mixer_lanes::store(c, owner.tag(), id, &target)?;
    query(c, sql, [stored, id.clone()])?;
    if let Some(width) = stereo {
        query(
            c,
            "INSERT OR REPLACE INTO mixer_route_format(kind,id,stereo) VALUES(?1,?2,?3)",
            [
                text(owner.tag()),
                id.clone(),
                Value::from_i64(i64::from(width)),
            ],
        )?;
    } else {
        query(
            c,
            "DELETE FROM mixer_route_format WHERE kind=?1 AND id=?2",
            [text(owner.tag()), id.clone()],
        )?;
    }
    Ok(())
}

pub(super) fn apply_route(
    tx: &StorageTransaction<'_>,
    revision: i64,
    owner: RouteOwner,
    id: &str,
    target: &str,
    width: Option<bool>,
) -> Result<()> {
    let c = tx.connection();
    let sql = match owner {
        RouteOwner::Channel => {
            "SELECT id,output_id FROM mixer_channel WHERE id=?1 AND visible=1 AND kind IN ('audio','instrument','aux')"
        }
        RouteOwner::Send => "SELECT source_id,target_id FROM mixer_send WHERE id=?1 AND visible=1",
    };
    let rows = query(c, sql, [text(id)])?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    let source = row[0].to_text().ok_or(DocumentError::InvalidDocument)?;
    let fallback = row[1].to_text().ok_or(DocumentError::InvalidDocument)?;
    let old_target = crate::mixer_lanes::effective_target(c, owner.tag(), id, fallback)?;
    let effective = match width {
        Some(stereo) => stereo,
        None => {
            query(
                c,
                "SELECT kind FROM mixer_channel WHERE id=?1 AND visible=1",
                [text(target)],
            )?
            .first()
            .and_then(|row| row[0].to_text())
                == Some("output")
        }
    };
    validate_target(tx, source, target, effective)?;
    if owner == RouteOwner::Send {
        unique_send(c, source, id, target, effective)?;
    }
    let widths = query(
        c,
        "SELECT stereo FROM mixer_route_format WHERE kind=?1 AND id=?2",
        [text(owner.tag()), text(id)],
    )?;
    let old_width = widths.first().and_then(|r| r[0].as_int()).map(|v| v != 0);
    let encode = |target: &str, width: Option<bool>| {
        rmp_serde::to_vec(&(target, width))
            .map_err(|_| DocumentError::InvalidCommand)
            .and_then(|bytes| blob(&bytes))
    };
    let before = encode(&old_target, old_width)?;
    let after = encode(target, width)?;
    restore(c, owner, &text(id), &after)?;
    record_values(c, revision, owner.tag(), id, before, after)
}
