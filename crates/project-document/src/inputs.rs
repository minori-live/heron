use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{blob, query, record_values, text},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackInput {
    /// One-based hardware channel, as shown by the driver.
    pub first: u16,
    pub stereo: bool,
    pub monitoring: bool,
}
impl Default for TrackInput {
    fn default() -> Self {
        Self {
            first: 1,
            stereo: true,
            monitoring: false,
        }
    }
}
impl TrackInput {
    pub fn channels(self) -> Vec<u32> {
        let first = u32::from(self.first);
        if self.stereo {
            vec![first, first + 1]
        } else {
            vec![first]
        }
    }
    fn valid(self) -> bool {
        self.first >= 1 && u32::from(self.first) + u32::from(self.stereo) <= 32
    }
}

impl StudioDocument {
    pub fn track_inputs(&self) -> Result<BTreeMap<String, TrackInput>> {
        let tx = self.working.db().read_transaction()?;
        query(
            tx.connection(),
            "SELECT channel_id,settings FROM track_input",
            [],
        )?
        .into_iter()
        .map(|row| {
            let [id, value] = row.as_slice() else {
                return Err(DocumentError::InvalidDocument);
            };
            let input: TrackInput =
                rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
                    .map_err(|_| DocumentError::InvalidDocument)?;
            if !input.valid() {
                return Err(DocumentError::InvalidDocument);
            }
            Ok((
                id.to_text()
                    .ok_or(DocumentError::InvalidDocument)?
                    .to_owned(),
                input,
            ))
        })
        .collect()
    }
    pub fn set_track_input(
        &mut self,
        channel: &str,
        input: TrackInput,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if !input.valid() {
            return Err(DocumentError::InvalidCommand);
        }
        let pack = |v: TrackInput| rmp_serde::to_vec(&v).map_err(|_| DocumentError::InvalidCommand);
        let bytes = pack(input)?;
        self.mixer_edit("input",&[channel.as_bytes(),&bytes],expected,op,|tx,revision| {
            let rows = query(tx.connection(),"SELECT i.settings FROM mixer_channel c LEFT JOIN track_input i ON c.id=i.channel_id WHERE c.id=?1 AND c.kind='audio' AND c.visible=1",[text(channel)])?;
            let value = rows.first().and_then(|r|r.first()).ok_or(DocumentError::InvalidCommand)?;
            let old = if value.to_blob().is_some() {value.clone()} else {blob(&pack(TrackInput::default())?)?};
            record_values(tx.connection(),revision,"input",channel,old,blob(&bytes)?)?;
            query(tx.connection(),"INSERT OR REPLACE INTO track_input(settings,channel_id) VALUES (?1,?2)",[blob(&bytes)?,text(channel)])?;
            Ok(())
        })
    }
}
