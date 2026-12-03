use std::collections::BTreeMap;

use heron_project_storage::Value;

use crate::catalog::{query, record_values, text};
use crate::{DocumentError, Result, StudioDocument};

impl StudioDocument {
    /// The empty scope addresses project notes. All other scopes are channel identities.
    pub fn workspace_notes(&self) -> Result<BTreeMap<String, String>> {
        let tx = self.working.db().read_transaction()?;
        query(
            tx.connection(),
            "SELECT scope,content FROM workspace_note WHERE content<>''",
            [],
        )?
        .into_iter()
        .map(|row| {
            Ok((
                row[0]
                    .to_text()
                    .ok_or(DocumentError::InvalidDocument)?
                    .to_owned(),
                row[1]
                    .to_text()
                    .ok_or(DocumentError::InvalidDocument)?
                    .to_owned(),
            ))
        })
        .collect()
    }

    pub fn set_workspace_note(
        &mut self,
        scope: &str,
        content: &str,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.mixer_edit(
            "workspace-note",
            &[scope.as_bytes(), content.as_bytes()],
            expected,
            op,
            |tx, revision| {
                let conn = tx.connection();
                if !scope.is_empty()
                    && query(
                        conn,
                        "SELECT id FROM mixer_channel WHERE visible=1 AND id=?1",
                        [text(scope)],
                    )?
                    .is_empty()
                {
                    return Err(DocumentError::InvalidCommand);
                }
                let previous = query(
                    conn,
                    "SELECT content FROM workspace_note WHERE scope=?1",
                    [text(scope)],
                )?;
                let old = previous
                    .first()
                    .map_or_else(|| text(""), |row| row[0].clone());
                query(
                    conn,
                    "INSERT OR REPLACE INTO workspace_note(scope,content) VALUES(?1,?2)",
                    [text(scope), text(content)],
                )?;
                record_values(conn, revision, "workspace-note", scope, old, text(content))
            },
        )
    }

    pub fn rename_channel(&mut self, id: &str, name: &str, expected: i64, op: &str) -> Result<i64> {
        if name.trim().is_empty() {
            return Err(DocumentError::InvalidCommand);
        }
        self.mixer_edit(
            "channel-name",
            &[id.as_bytes(), name.as_bytes()],
            expected,
            op,
            |tx, revision| {
                let conn = tx.connection();
                let rows = query(
                    conn,
                    "SELECT name FROM mixer_channel WHERE visible=1 AND id=?1",
                    [text(id)],
                )?;
                let old = rows.first().ok_or(DocumentError::InvalidCommand)?[0].clone();
                query(
                    conn,
                    "UPDATE mixer_channel SET name=?1 WHERE id=?2",
                    [text(name), text(id)],
                )?;
                record_values(conn, revision, "channel-name", id, old, text(name))
            },
        )
    }

    pub fn remove_midi_clip(&mut self, id: &str, expected: i64, op: &str) -> Result<i64> {
        self.mixer_edit("hide-midi-clip",&[id.as_bytes()],expected,op,|tx,revision|{
            let conn=tx.connection();
            let rows=query(conn,"SELECT c.id FROM midi_clip c JOIN musical_edit e ON e.id=c.edit_id LEFT JOIN midi_clip_hidden h ON h.clip_id=c.id WHERE c.id=?1 AND e.visible=1 AND coalesce(h.hidden,0)=0",[text(id)])?;
            if rows.is_empty(){return Err(DocumentError::InvalidCommand);}
            query(conn,"INSERT OR REPLACE INTO midi_clip_hidden(clip_id,hidden) VALUES(?1,1)",[text(id)])?;
            record_values(conn,revision,"hide-midi-clip",id,Value::from_i64(0),Value::from_i64(1))
        })
    }
}

impl StudioDocument {
    pub fn move_track(
        &mut self,
        id: &str,
        destination: usize,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.mixer_edit("track-order",&[id.as_bytes(),&(destination as u64).to_be_bytes()],expected,op,|tx,rev|{
            let conn=tx.connection();let rows=query(conn,"SELECT id,sort_order FROM mixer_channel WHERE visible=1 AND kind IN ('audio','instrument') AND id<>'metronome' ORDER BY sort_order",[])?;
            let before:Vec<(String,i64)>=rows.iter().map(|row|Ok((row[0].to_text().ok_or(DocumentError::InvalidDocument)?.into(),row[1].as_int().ok_or(DocumentError::InvalidDocument)?))).collect::<Result<_>>()?;
            let start=before.iter().position(|(i,_)|i==id).ok_or(DocumentError::InvalidCommand)?;
            if destination>=before.len()||destination==start{return Err(DocumentError::InvalidCommand);}
            let mut ids:Vec<_>=before.iter().map(|(id,_)|id.clone()).collect();let track=ids.remove(start);ids.insert(destination,track);
            let after:Vec<_>=ids.into_iter().zip(before.iter().map(|(_,n)|*n)).collect();
            let old=crate::catalog::blob(&rmp_serde::to_vec(&before).map_err(|_|DocumentError::InvalidDocument)?)?;
            let value=crate::catalog::blob(&rmp_serde::to_vec(&after).map_err(|_|DocumentError::InvalidDocument)?)?;
            restore_order(conn,&value)?;record_values(conn,rev,"track-order",id,old,value)
        })
    }
}
pub(crate) fn restore_order(
    conn: &std::sync::Arc<heron_project_storage::Connection>,
    value: &Value,
) -> Result<()> {
    let positions: Vec<(String, i64)> =
        rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?;
    for (id, _) in &positions {
        query(
            conn,
            "UPDATE mixer_channel SET sort_order=-sort_order-1 WHERE id=?1",
            [text(id)],
        )?;
    }
    for (id, order) in positions {
        query(
            conn,
            "UPDATE mixer_channel SET sort_order=?1 WHERE id=?2",
            [Value::from_i64(order), text(&id)],
        )?;
    }
    Ok(())
}

impl StudioDocument {
    pub fn set_project_end(&mut self, tick: u64, expected: i64, op: &str) -> Result<i64> {
        let tick = i64::try_from(tick)
            .ok()
            .filter(|n| *n > 0)
            .ok_or(DocumentError::InvalidCommand)?;
        self.mixer_edit(
            "project-end",
            &[&tick.to_be_bytes()],
            expected,
            op,
            |tx, rev| {
                let conn = tx.connection();
                let rows = query(
                    conn,
                    "SELECT end_tick FROM studio_timeline WHERE singleton=1",
                    [],
                )?;
                let old = rows.first().ok_or(DocumentError::InvalidDocument)?[0].clone();
                query(
                    conn,
                    "UPDATE studio_timeline SET end_tick=?1 WHERE singleton=1",
                    [Value::from_i64(tick)],
                )?;
                record_values(conn, rev, "project-end", "", old, Value::from_i64(tick))
            },
        )
    }
}
