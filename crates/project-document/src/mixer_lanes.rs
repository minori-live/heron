use super::{
    Channel, DocumentError, Result,
    catalog::{query, text},
};
use heron_project_storage::{Connection, Value};
use std::sync::Arc;

/// BUS lanes carry signal independently of the presence of a receiving AUX strip.
pub fn bus_lane(target: &str) -> Option<u16> {
    let lane = target.strip_prefix("bus:")?.parse::<u16>().ok()?;
    (1..=256).contains(&lane).then_some(lane)
}
pub fn route_consumers<'a>(
    target: &str,
    stereo: bool,
    channels: &'a [Channel],
) -> Vec<&'a Channel> {
    let direct = channels.iter().find(|c| c.id == target);
    let Some(first) = bus_lane(target).or_else(|| direct.and_then(|c| c.input_bus)) else {
        return direct.into_iter().collect();
    };
    let last = first + u16::from(stereo);
    channels
        .iter()
        .filter(|c| {
            c.input_bus
                .is_some_and(|input| input <= last && input + u16::from(c.bus_stereo) >= first)
        })
        .collect()
}
pub(super) fn effective_target(
    c: &Arc<Connection>,
    kind: &str,
    id: &str,
    fallback: &str,
) -> Result<String> {
    let set = query(
        c,
        "SELECT first_lane FROM mixer_route_lane WHERE kind=?1 AND id=?2",
        [text(kind), text(id)],
    )?;
    Ok(if let Some(row) = set.first() {
        format!(
            "bus:{}",
            row[0].as_int().ok_or(DocumentError::InvalidDocument)?
        )
    } else {
        fallback.into()
    })
}
pub(super) fn store(c: &Arc<Connection>, kind: &str, id: &Value, target: &str) -> Result<Value> {
    if let Some(first) = bus_lane(target) {
        query(
            c,
            "INSERT OR REPLACE INTO mixer_route_lane(kind,id,first_lane) VALUES(?1,?2,?3)",
            [text(kind), id.clone(), Value::from_i64(i64::from(first))],
        )?;
        // Older project tables require a channel foreign key. The lane overrides
        // this fallback in every reader; it survives the removal of an AUX.
        query(c,"SELECT id FROM mixer_channel WHERE kind='output' AND visible=1 ORDER BY sort_order LIMIT 1",[])?.first().map(|r|r[0].clone()).ok_or(DocumentError::InvalidDocument)
    } else {
        query(
            c,
            "DELETE FROM mixer_route_lane WHERE kind=?1 AND id=?2",
            [text(kind), id.clone()],
        )?;
        Ok(text(target))
    }
}
pub(super) fn consumers(c: &Arc<Connection>, target: &str, stereo: bool) -> Result<Vec<String>> {
    let lane = if let Some(first) = bus_lane(target) {
        Some(i64::from(first))
    } else {
        let dest = query(
            c,
            "SELECT input_bus FROM mixer_channel WHERE id=?1 AND visible=1 AND kind IN ('aux','output')",
            [text(target)],
        )?;
        dest.first().ok_or(DocumentError::InvalidCommand)?[0].as_int()
    };
    if let Some(first) = lane {
        let last = first + i64::from(stereo);
        if last > 256 {
            return Err(DocumentError::InvalidCommand);
        }
        query(
            c,
            "SELECT id FROM studio_bus_inputs WHERE lane<=?2 AND lane+stereo>=?1",
            [Value::from_i64(first), Value::from_i64(last)],
        )?
        .into_iter()
        .map(|r| Ok(r[0].to_text().ok_or(DocumentError::InvalidDocument)?.into()))
        .collect()
    } else {
        Ok(vec![target.into()])
    }
}

impl super::StudioDocument {
    pub fn set_aux_input(
        &mut self,
        id: &str,
        first: u16,
        stereo: bool,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if !(1..=256 - u16::from(stereo)).contains(&first) {
            return Err(DocumentError::InvalidCommand);
        }
        self.mixer_edit(
            "aux-input",
            &[id.as_bytes(), &first.to_le_bytes(), &[u8::from(stereo)]],
            expected,
            op,
            |tx, rev| {
                let c = tx.connection();
                if query(
                    c,
                    "SELECT id FROM studio_bus_inputs WHERE id=?1",
                    [text(id)],
                )?
                .is_empty()
                {
                    return Err(DocumentError::InvalidCommand);
                }
                let old = query(
                    c,
                    "SELECT first_lane*2+stereo FROM mixer_bus_input WHERE id=?1",
                    [text(id)],
                )?
                .first()
                .map(|r| r[0].clone())
                .unwrap_or(Value::from_i64(0));
                let new = Value::from_i64(i64::from(first) * 2 + i64::from(stereo));
                restore_input(c, &text(id), &new)?;
                let graph = crate::plugin_audio::connections(tx, false, None)?;
                for row in query(
                    c,
                    "SELECT source FROM studio_signal_edges WHERE target=?1",
                    [text(id)],
                )? {
                    if !graph
                        .can_connect(row[0].to_text().ok_or(DocumentError::InvalidDocument)?, id)
                    {
                        return Err(DocumentError::InvalidCommand);
                    }
                }
                crate::catalog::record_values(c, rev, "aux-input", id, old, new)
            },
        )
    }
}
pub(crate) fn restore_input(c: &Arc<Connection>, id: &Value, packed: &Value) -> Result<()> {
    let v = packed.as_int().ok_or(DocumentError::InvalidDocument)?;
    if v == 0 {
        query(c, "DELETE FROM mixer_bus_input WHERE id=?1", [id.clone()])?;
    } else {
        query(
            c,
            "INSERT OR REPLACE INTO mixer_bus_input(id,first_lane,stereo) VALUES(?1,?2,?3)",
            [id.clone(), Value::from_i64(v / 2), Value::from_i64(v % 2)],
        )?;
    }
    Ok(())
}
