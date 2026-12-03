use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{blob, query, record_values, text},
};
use heron_dsp_runtime::protocol::ApplicationCaptureLogicalTarget;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackInput {
    /// One-based hardware channel, as shown by the driver.
    pub first: u16,
    pub stereo: bool,
    pub monitoring: bool,
    #[serde(default)]
    pub armed: bool,
    /// Portable application identity. The engine resolves the current process at activation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application: Option<ApplicationCaptureLogicalTarget>,
}
impl Default for TrackInput {
    fn default() -> Self {
        Self {
            first: 1,
            stereo: true,
            monitoring: false,
            armed: false,
            application: None,
        }
    }
}
impl TrackInput {
    pub fn channels(&self) -> Vec<u32> {
        let first = if self.application.is_some() {
            1
        } else {
            u32::from(self.first)
        };
        if self.stereo {
            vec![first, first + 1]
        } else {
            vec![first]
        }
    }
    fn valid(&self) -> bool {
        self.first >= 1
            && u32::from(self.first) + u32::from(self.stereo) <= 32
            && self.application.as_ref().is_none_or(|target| {
                !target.platform.is_empty()
                    && (!target.executable_path.is_empty()
                        || target
                            .bundle_identifier
                            .as_ref()
                            .is_some_and(|name| !name.is_empty()))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiTrackInput {
    pub armed: bool,
    pub port_id: Option<String>,
    pub port_name: Option<String>,
    /// Zero-based wire channel. None listens to all 16 channels.
    pub channel: Option<u8>,
    #[serde(default = "MidiTrackInput::default_monitoring")]
    pub monitoring: bool,
}
impl Default for MidiTrackInput {
    fn default() -> Self {
        Self {
            armed: false,
            port_id: None,
            port_name: None,
            channel: None,
            monitoring: Self::default_monitoring(),
        }
    }
}
impl MidiTrackInput {
    fn default_monitoring() -> bool {
        true
    }

    fn valid(&self) -> bool {
        self.channel.is_none_or(|n| n < 16) && self.port_id.as_ref().is_none_or(|id| !id.is_empty())
    }
}

impl StudioDocument {
    pub fn track_inputs(&self) -> Result<BTreeMap<String, TrackInput>> {
        self.read_inputs("audio", |input: &TrackInput| input.valid())
    }
    pub fn midi_track_inputs(&self) -> Result<BTreeMap<String, MidiTrackInput>> {
        self.read_inputs("instrument", MidiTrackInput::valid)
    }
    fn read_inputs<T: serde::de::DeserializeOwned>(
        &self,
        kind: &str,
        valid: impl Fn(&T) -> bool,
    ) -> Result<BTreeMap<String, T>> {
        let tx = self.working.db().read_transaction()?;
        query(
            tx.connection(),
            "SELECT i.channel_id,i.settings FROM track_input i JOIN mixer_channel c ON i.channel_id=c.id WHERE c.kind=?1 AND c.visible=1",
            [text(kind)],
        )?
        .into_iter()
        .map(|row| {
            let [id, value] = row.as_slice() else {
                return Err(DocumentError::InvalidDocument);
            };
            let input: T =
                rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
                    .map_err(|_| DocumentError::InvalidDocument)?;
            if !valid(&input) {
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
        self.persist_input("audio", channel, &input, expected, op)
    }

    pub fn set_midi_track_input(
        &mut self,
        channel: &str,
        input: &MidiTrackInput,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if !input.valid() {
            return Err(DocumentError::InvalidCommand);
        }
        self.persist_input("instrument", channel, input, expected, op)
    }

    fn persist_input<T: Serialize + Default>(
        &mut self,
        kind: &str,
        channel: &str,
        input: &T,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let pack = |v: &T| rmp_serde::to_vec(v).map_err(|_| DocumentError::InvalidCommand);
        let bytes = pack(input)?;
        self.mixer_edit(
            "input",
            &[channel.as_bytes(), &bytes],
            expected,
            op,
            |tx, revision| {
                let connection = tx.connection();
                let rows = query(
                    connection,
                    "SELECT i.settings FROM mixer_channel c LEFT JOIN track_input i ON c.id=i.channel_id
                     WHERE c.id=?1 AND c.kind=?2 AND c.visible=1",
                    [text(channel),text(kind)],
                )?;
                let value = rows.first().and_then(|row| row.first()).ok_or(DocumentError::InvalidCommand)?;
                let old = if value.to_blob().is_some() {
                    value.clone()
                } else {
                    blob(&pack(&T::default())?)?
                };
                record_values(connection, revision, "input", channel, old, blob(&bytes)?)?;
                query(connection, "INSERT OR REPLACE INTO track_input(settings,channel_id) VALUES (?1,?2)", [blob(&bytes)?, text(channel)])?;
                Ok(())
            },
        )
    }
}
