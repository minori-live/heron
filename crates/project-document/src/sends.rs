use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{blob, query, record, record_values, text},
};
use heron_dsp_runtime::protocol::LiveMixerSendTap;
use heron_project_storage::{StorageTransaction, Value};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendSettings {
    pub tap: LiveMixerSendTap,
    pub level_db: f64,
    pub enabled: bool,
}

impl SendSettings {
    fn bytes(&self) -> Result<Vec<u8>> {
        if !(-90.0..=12.0).contains(&self.level_db) {
            return Err(DocumentError::InvalidCommand);
        }
        rmp_serde::to_vec(self).map_err(|_| DocumentError::InvalidCommand)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioSend {
    pub id: String,
    pub source: String,
    pub target: String,
    pub settings: SendSettings,
}

pub(super) fn check_connection(
    tx: &StorageTransaction<'_>,
    source: &str,
    target: &str,
) -> Result<()> {
    let sql = "SELECT id,output_id FROM mixer_channel WHERE visible=1 AND output_id IS NOT NULL
        UNION ALL SELECT source_id,target_id FROM mixer_send WHERE visible=1";
    let rows = query(tx.connection(), sql, [])?;
    let mut edges = HashMap::<&str, Vec<&str>>::new();
    for row in &rows {
        let [from, to] = row.as_slice() else {
            return Err(DocumentError::InvalidDocument);
        };
        edges
            .entry(from.to_text().ok_or(DocumentError::InvalidDocument)?)
            .or_default()
            .push(to.to_text().ok_or(DocumentError::InvalidDocument)?);
    }
    let mut next = vec![target];
    let mut visited = HashSet::new();
    while let Some(channel) = next.pop() {
        if channel == source {
            return Err(DocumentError::InvalidCommand);
        }
        if visited.insert(channel)
            && let Some(outputs) = edges.get(channel)
        {
            next.extend(outputs)
        }
    }
    Ok(())
}

impl StudioDocument {
    pub fn sends(&self) -> Result<Vec<StudioSend>> {
        let tx = self.working.db().read_transaction()?;
        query(
            tx.connection(),
            "SELECT id,source_id,target_id,settings FROM mixer_send WHERE visible=1 ORDER BY rowid",
            [],
        )?
        .into_iter()
        .map(|row| {
            let [id, source, target, settings] = row.as_slice() else {
                return Err(DocumentError::InvalidDocument);
            };
            let string = |v: &Value| {
                v.to_text()
                    .map(str::to_owned)
                    .ok_or(DocumentError::InvalidDocument)
            };
            Ok(StudioSend {
                id: string(id)?,
                source: string(source)?,
                target: string(target)?,
                settings: rmp_serde::from_slice(
                    settings.to_blob().ok_or(DocumentError::InvalidDocument)?,
                )
                .map_err(|_| DocumentError::InvalidDocument)?,
            })
        })
        .collect()
    }

    pub fn add_send(&mut self, send: &StudioSend, expected: i64, op: &str) -> Result<i64> {
        let bytes = send.settings.bytes()?;
        self.mixer_edit("add-send",&[send.id.as_bytes(),send.source.as_bytes(),send.target.as_bytes(),&bytes],expected,op,|tx,revision|{
            let conn=tx.connection();
            let valid=query(conn,"SELECT 1 FROM mixer_channel s,mixer_channel t WHERE s.id=?1 AND t.id=?2 AND s.visible=1 AND t.visible=1
                AND s.kind IN ('audio','instrument','aux') AND t.kind IN ('aux','output')",[text(&send.source),text(&send.target)])?;
            if send.id.is_empty() || valid.is_empty() || !query(conn,"SELECT 1 FROM mixer_send WHERE id=?1",[text(&send.id)])?.is_empty(){return Err(DocumentError::InvalidCommand)}
            check_connection(tx,&send.source,&send.target)?;
            query(conn,"INSERT INTO mixer_send(id,source_id,target_id,settings) VALUES (?1,?2,?3,?4)",[text(&send.id),text(&send.source),text(&send.target),blob(&bytes)?])?;
            record(conn,revision,"send",&send.id,0.0,1.0)
        })
    }

    pub fn set_send(
        &mut self,
        id: &str,
        settings: Option<&SendSettings>,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let bytes = settings.map(SendSettings::bytes).transpose()?;
        self.mixer_edit(
            "set-send",
            &[id.as_bytes(), bytes.as_deref().unwrap_or_default()],
            expected,
            op,
            |tx, revision| {
                let conn = tx.connection();
                let rows = query(
                    conn,
                    "SELECT settings FROM mixer_send WHERE id=?1 AND visible=1",
                    [text(id)],
                )?;
                let previous = rows
                    .first()
                    .and_then(|r| r.first())
                    .ok_or(DocumentError::InvalidCommand)?;
                if let Some(new) = &bytes {
                    record_values(
                        conn,
                        revision,
                        "send-settings",
                        id,
                        previous.clone(),
                        blob(new)?,
                    )?;
                    query(
                        conn,
                        "UPDATE mixer_send SET settings=?1 WHERE id=?2",
                        [blob(new)?, text(id)],
                    )?;
                } else {
                    record(conn, revision, "send", id, 1.0, 0.0)?;
                    query(
                        conn,
                        "UPDATE mixer_send SET visible=0 WHERE id=?1",
                        [text(id)],
                    )?;
                }
                Ok(())
            },
        )
    }
}
