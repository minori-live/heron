use super::*;
use crate::{catalog::blob, plugin_audio::PluginAudio};
use heron_project_storage::Connection;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

pub(crate) fn visible_channels(c: &Arc<Connection>) -> Result<BTreeSet<String>> {
    query(c, "SELECT id FROM mixer_channel WHERE visible=1", [])?
        .into_iter()
        .map(|row| {
            Ok(row[0]
                .to_text()
                .ok_or(DocumentError::InvalidDocument)?
                .to_owned())
        })
        .collect()
}
#[derive(Serialize, Deserialize)]
struct Removed {
    routes: Vec<String>,
    sidechains: Vec<(String, PluginAudio)>,
}
impl StudioDocument {
    pub fn remove_channel(&mut self, id: &str, expected: i64, op: &str) -> Result<i64> {
        self.mixer_edit("remove-channel",&[id.as_bytes()],expected,op,|tx,revision|{
            let c=tx.connection();
            if matches!(id,"master"|"metronome"){return Err(DocumentError::InvalidCommand)}
            let kinds=query(c,"SELECT kind FROM mixer_channel WHERE id=?1 AND visible=1",[text(id)])?;
            let kind=kinds.first().and_then(|r|r[0].to_text()).ok_or(DocumentError::InvalidCommand)?;
            let routes=query(c,"SELECT id FROM studio_signal_routes WHERE kind='channel-output' AND target=?1 AND id NOT IN(SELECT id FROM mixer_route_lane WHERE kind='channel-output')",[text(id)])?.iter()
                .map(|row|Ok(row[0].to_text().ok_or(DocumentError::InvalidDocument)?.to_owned())).collect::<Result<Vec<_>>>()?;
            if kind=="output"&&(!routes.is_empty()||query(c,"SELECT id FROM mixer_channel WHERE kind='output' AND visible=1 AND id!=?1",[text(id)])?.is_empty()
                ||!query(c,"SELECT id FROM studio_signal_routes WHERE kind='send-route' AND target=?1 AND id NOT IN(SELECT id FROM mixer_route_lane WHERE kind='send-route')",[text(id)])?.is_empty()){return Err(DocumentError::InvalidCommand)}
            let mut sidechains=Vec::new();
            for row in query(c,"SELECT a.slot_id,a.routing FROM plugin_audio a JOIN studio_plugin p ON p.id=a.slot_id WHERE p.visible=1 AND p.channel!=?1",[text(id)])?{
                let audio=PluginAudio::decode(row[1].to_blob())?;
                if audio.buses.iter().any(|bus|bus.source_channel_id.as_deref()==Some(id)){
                    sidechains.push((row[0].to_text().ok_or(DocumentError::InvalidDocument)?.into(),audio))
                }
            }
            let bytes=rmp_serde::to_vec(&Removed{routes,sidechains}).map_err(|_|DocumentError::InvalidDocument)?;
            let value=blob(&bytes)?;
            restore_removed(c,&text(id),&value,true)?;
            record_values(c,revision,"remove-channel",id,value.clone(),value)
        })
    }
}
pub(crate) fn restore_removed(
    c: &Arc<Connection>,
    id: &Value,
    value: &Value,
    remove: bool,
) -> Result<()> {
    let removed: Removed =
        rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?;
    query(
        c,
        "UPDATE mixer_channel SET visible=?1 WHERE id=?2",
        [Value::from_i64(i64::from(!remove)), id.clone()],
    )?;
    if !removed.routes.is_empty() {
        let fallback = query(
            c,
            "SELECT id FROM mixer_channel WHERE kind='output' AND visible=1 ORDER BY sort_order LIMIT 1",
            [],
        )?;
        let dest = if remove {
            fallback.first().ok_or(DocumentError::InvalidCommand)?[0].clone()
        } else {
            id.clone()
        };
        for route in &removed.routes {
            query(
                c,
                "UPDATE mixer_channel SET output_id=?1 WHERE id=?2",
                [dest.clone(), text(route)],
            )?;
        }
    }
    for (slot, mut audio) in removed.sidechains {
        if remove {
            for bus in &mut audio.buses {
                if bus.source_channel_id.as_deref() == id.to_text() {
                    bus.source_channel_id = None
                }
            }
        }
        query(
            c,
            "UPDATE plugin_audio SET routing=?1 WHERE slot_id=?2",
            [blob(&audio.bytes()?)?, text(&slot)],
        )?;
    }
    Ok(())
}
