use super::*;
use heron_project_storage::Connection;
use std::sync::Arc;

type Placement = (String, String, u32);

impl StudioDocument {
    /// Moves an existing insert before a particular insert, or to the end of a chain.
    pub fn move_insert(
        &mut self,
        id: &str,
        target: &str,
        before: Option<&str>,
        expected: i64,
        operation: &str,
    ) -> Result<i64> {
        if before == Some("") {
            return Err(DocumentError::InvalidCommand);
        }
        self.mixer_edit("plugin-move", &[id.as_bytes(), target.as_bytes(), before.unwrap_or("").as_bytes()], expected, operation, |tx, rev| {
            let c = tx.connection();
            let rows = query(c, "SELECT p.channel,p.slot FROM studio_plugin p JOIN mixer_channel source ON source.id=p.channel JOIN mixer_channel target ON target.id=?2 WHERE p.id=?1 AND p.visible=1 AND source.visible=1 AND p.instrument=0 AND target.visible=1 AND target.kind!='master'", [text(id), text(target)])?;
            let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
            let from = (id.to_owned(), string(&row[0])?, u32_value(&row[1])?);
            crate::plugin_audio::read(tx, id)?.validate(tx, false, id, target, false)?;
            let rows = query(c, "SELECT id,slot FROM studio_plugin WHERE channel=?1 AND visible=1 AND instrument=0 AND id!=?2 ORDER BY slot", [text(target), text(id)])?;
            let mut slots = rows.into_iter().map(|r| Ok((string(&r[0])?, target.to_owned(), u32_value(&r[1])?))).collect::<Result<Vec<Placement>>>()?;
            let index = match before {
                Some(next) => slots.iter().position(|slot| slot.0==next).ok_or(DocumentError::InvalidCommand)?,
                None => slots.len(),
            };
            slots.insert(index, from);
            let mut old = Vec::new();
            let mut new = Vec::new();
            for (order, previous) in slots.into_iter().enumerate() {
                let order = u32::try_from(order).map_err(|_| DocumentError::InvalidCommand)?;
                if previous.1 != target || previous.2 != order {
                    new.push((previous.0.clone(), target.to_owned(), order));
                    old.push(previous);
                }
            }
            let pack = |list: &[Placement]| blob(&rmp_serde::to_vec(list).map_err(|_| DocumentError::InvalidCommand)?);
            let new = pack(&new)?;
            restore_move(c, &new)?;
            catalog::record_values(c, rev, "plugin-move", id, pack(&old)?, new)
        })
    }
}

pub(crate) fn restore_move(c: &Arc<Connection>, value: &Value) -> Result<()> {
    let placements: Vec<Placement> =
        rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?;
    for (id, channel, slot) in placements {
        query(
            c,
            "UPDATE studio_plugin SET channel=?2,slot=?3 WHERE id=?1",
            [text(&id), text(&channel), num(i64::from(slot))],
        )?;
    }
    Ok(())
}

pub(super) fn hide_replaced(c: &Arc<Connection>, previous: &str, slot: &PluginSlot) -> Result<()> {
    let rows = query(
        c,
        "SELECT channel,slot,instrument FROM studio_plugin WHERE id=?1 AND visible=1",
        [text(previous)],
    )?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    if row[0].to_text() != Some(slot.channel.as_str())
        || row[1].as_int() != Some(i64::from(slot.slot))
        || flag(&row[2])? != slot.instrument
    {
        return Err(DocumentError::InvalidCommand);
    }
    query(
        c,
        "UPDATE studio_plugin SET visible=0 WHERE id=?1",
        [text(previous)],
    )?;
    Ok(())
}

pub(super) fn swap(c: &Arc<Connection>, rev: i64, id: &str, other: &str) -> Result<()> {
    let rows = query(
        c,
        "SELECT a.slot,b.slot FROM studio_plugin a JOIN studio_plugin b ON a.channel=b.channel WHERE a.id=?1 AND b.id=?2 AND a.visible=1 AND b.visible=1 AND a.instrument=0 AND b.instrument=0 AND a.id!=b.id",
        [text(id), text(other)],
    )?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    let a = u32_value(&row[0])?;
    let b = u32_value(&row[1])?;
    let values = |s, t| {
        rmp_serde::to_vec(&(other, s, t))
            .map_err(|_| DocumentError::InvalidCommand)
            .and_then(|bytes| blob(&bytes))
    };
    let old = values(a, b)?;
    let new = values(b, a)?;
    restore_pair(c, &text("plugin-swap"), &text(id), &new, true)?;
    catalog::record_values(c, rev, "plugin-swap", id, old, new)
}

pub(crate) fn restore_pair(
    c: &Arc<Connection>,
    kind: &Value,
    id: &Value,
    value: &Value,
    redo: bool,
) -> Result<()> {
    if kind.to_text() == Some("plugin-replace") {
        query(
            c,
            "UPDATE studio_plugin SET visible=CASE id WHEN ?1 THEN ?3 ELSE ?4 END WHERE id IN (?1,?2)",
            [
                id.clone(),
                value.clone(),
                num(i64::from(redo)),
                num(i64::from(!redo)),
            ],
        )?;
    } else {
        let bytes = value.to_blob().ok_or(DocumentError::InvalidDocument)?;
        let (other, a, b): (String, u32, u32) =
            rmp_serde::from_slice(bytes).map_err(|_| DocumentError::InvalidDocument)?;
        query(
            c,
            "UPDATE studio_plugin SET slot=CASE id WHEN ?1 THEN ?3 ELSE ?4 END WHERE id IN (?1,?2)",
            [
                id.clone(),
                text(&other),
                num(i64::from(a)),
                num(i64::from(b)),
            ],
        )?;
    }
    Ok(())
}
