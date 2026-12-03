use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{blob, query, record, record_values, text},
};
use heron_dsp_runtime::protocol::LiveMixerSendTap;
use heron_project_storage::Value;
use serde::{Deserialize, Serialize};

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

impl StudioDocument {
    pub fn sends(&self) -> Result<Vec<StudioSend>> {
        let tx = self.working.db().read_transaction()?;
        query(
            tx.connection(),
            "SELECT s.id,s.source_id,CASE WHEN l.first_lane IS NOT NULL OR di.id IS NOT NULL THEN 'bus:'||cast(r.lane AS TEXT) ELSE s.target_id END,s.settings FROM mixer_send s JOIN studio_signal_routes r ON r.id=s.id AND r.kind='send-route' LEFT JOIN mixer_route_lane l ON l.kind='send-route' AND l.id=s.id LEFT JOIN mixer_bus_input di ON di.id=s.target_id ORDER BY s.rowid",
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
        self.insert_send(send, None, expected, op)
    }

    pub(super) fn insert_send(
        &mut self,
        send: &StudioSend,
        stereo: Option<bool>,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let mut bytes = send.settings.bytes()?;
        let settings_len = bytes.len();
        if let Some(width) = stereo {
            bytes.push(u8::from(width));
        }

        self.mixer_edit("add-send",&[send.id.as_bytes(),send.source.as_bytes(),send.target.as_bytes(),&bytes],expected,op,|tx,revision|{
            let conn=tx.connection();
            let valid=query(conn,"SELECT 1 FROM mixer_channel WHERE id=?1 AND visible=1 AND kind IN ('audio','instrument','aux')",[text(&send.source)])?;
            if send.id.is_empty() || valid.is_empty() || !query(conn,"SELECT 1 FROM mixer_send WHERE id=?1",[text(&send.id)])?.is_empty(){return Err(DocumentError::InvalidCommand)}
            let effective=match stereo{Some(width)=>width,None=>query(conn,"SELECT kind FROM mixer_channel WHERE id=?1",[text(&send.target)])?.first().and_then(|r|r[0].to_text())==Some("output")};
            crate::mixer_routes::validate_target(tx,&send.source,&send.target,effective)?;
            crate::mixer_routes::unique_send(conn,&send.source,&send.id,&send.target,effective)?;
            let stored=crate::mixer_lanes::store(conn,"send-route",&text(&send.id),&send.target)?;
            if let Some(width)=stereo{query(conn,"INSERT INTO mixer_route_format(kind,id,stereo) VALUES(\'send-route\',?1,?2)",[text(&send.id),Value::from_i64(i64::from(width))])?;}
            query(conn,"INSERT INTO mixer_send(id,source_id,target_id,settings) VALUES (?1,?2,?3,?4)",[text(&send.id),text(&send.source),stored,blob(&bytes[..settings_len])?])?;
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
