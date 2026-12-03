use std::sync::Arc;

use heron_project_storage::{Connection, StorageTransaction, Value};
use uuid::Uuid;

use crate::catalog::{blob, query, record_values, text};
use crate::{DocumentError, Result, StudioDocument};

pub(crate) fn insert(tx: &StorageTransaction<'_>, channel: &str, kind: &str) -> Result<()> {
    // Electron assigns a per-kind ordinal and an independent UUID to each arrangement track.
    query(
        tx.connection(),
        "INSERT INTO studio_track_order(channel_id,track_id,sort_order)
         SELECT ?1,?2,count(*) FROM mixer_channel
         WHERE kind=?3 AND id<>?1 AND id<>'metronome' AND visible=1",
        [text(channel), text(&Uuid::new_v4().to_string()), text(kind)],
    )?;
    Ok(())
}

type Position = (String, Option<i64>);

impl StudioDocument {
    pub fn timeline_channel_ids(&self) -> Result<Vec<String>> {
        let tx = self.working.db().read_transaction()?;
        query(
            tx.connection(),
            "SELECT channel_id FROM studio_arrangement_tracks ORDER BY position,track_id",
            [],
        )?
        .into_iter()
        .map(|row| {
            row[0]
                .to_text()
                .map(str::to_owned)
                .ok_or(DocumentError::InvalidDocument)
        })
        .collect()
    }

    pub fn move_track(
        &mut self,
        id: &str,
        destination: usize,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.mixer_edit("track-order", &[id.as_bytes(), &(destination as u64).to_be_bytes()], expected, op, |tx, revision| {
            let conn = tx.connection();
            let rows = query(conn,
                "SELECT channel_id,stored_order FROM studio_arrangement_tracks ORDER BY position,track_id", [])?;
            let before = rows.iter().map(|row| Ok((
                row[0].to_text().ok_or(DocumentError::InvalidDocument)?.to_owned(),
                row[1].as_int(),
            ))).collect::<Result<Vec<Position>>>()?;
            let start = before.iter().position(|(track, _)| track == id).ok_or(DocumentError::InvalidCommand)?;
            if destination >= before.len() || destination == start {
                return Err(DocumentError::InvalidCommand);
            }
            let mut after = before.clone();
            let track = after.remove(start);
            after.insert(destination, track);
            for (index, (_, order)) in after.iter_mut().enumerate() {
                *order = Some(index as i64);
            }
            let old = encode(&before)?;
            let new = encode(&after)?;
            restore(conn, &new)?;
            record_values(conn, revision, "arrangement-order", id, old, new)
        })
    }
}

fn encode(positions: &[Position]) -> Result<Value> {
    blob(&rmp_serde::to_vec(positions).map_err(|_| DocumentError::InvalidDocument)?)
}

pub(crate) fn restore(conn: &Arc<Connection>, value: &Value) -> Result<()> {
    let positions: Vec<Position> =
        rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?;
    for (id, order) in positions {
        query(conn,
            "INSERT INTO studio_track_order(channel_id,track_id,sort_order) VALUES(?1,'track:'||?1,?2)
             ON CONFLICT(channel_id) DO UPDATE SET sort_order=excluded.sort_order",
            [text(&id), order.map_or(Value::Null, Value::from_i64)],
        )?;
    }
    Ok(())
}
