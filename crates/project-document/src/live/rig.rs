use super::{
    ChannelField, Field,
    repository::{check_target, encode},
};
use crate::catalog::{blob, query, text};
use crate::{DocumentError, Result};
use heron_dsp_runtime::protocol::AudioEngineConfig;
use heron_project_storage::{StorageTransaction as Tx, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelKind {
    Audio,
    Instrument,
    Aux,
    Master,
    Output,
}

impl ChannelKind {
    fn name(&self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Instrument => "instrument",
            Self::Aux => "aux",
            Self::Master => "master",
            Self::Output => "output",
        }
    }
    fn parse(kind: &str) -> Result<Self> {
        [
            Self::Audio,
            Self::Instrument,
            Self::Aux,
            Self::Master,
            Self::Output,
        ]
        .into_iter()
        .find(|k| k.name() == kind)
        .ok_or(DocumentError::InvalidDocument)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveChannel {
    pub id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub output: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SendTap {
    Pre,
    Post,
    PostPan,
}
impl SendTap {
    fn name(&self) -> &'static str {
        match self {
            Self::Pre => "pre",
            Self::Post => "post",
            Self::PostPan => "post-pan",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSend {
    pub id: String,
    pub source: String,
    pub destination: String,
    pub tap: SendTap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelativeEncoding {
    One127,
    TwosComplement,
    BinaryOffset,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiInput {
    Note,
    Absolute,
    Relative(RelativeEncoding),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiMessage {
    Note,
    ControlChange,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiSwitch {
    Toggle,
    Absolute,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiBinding {
    pub id: String,
    pub port_id: String,
    pub port_name: String,
    pub channel: u8,
    pub message: MidiMessage,
    pub number: u8,
    pub input: MidiInput,
    pub target: Field,
    pub switch: Option<MidiSwitch>,
    pub transform_profile: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigConfiguration {
    pub name: String,
    pub sample_rate: u32,
    pub audio: Option<AudioEngineConfig>,
    pub enabled_midi_devices: Vec<String>,
}

impl Default for RigConfiguration {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            sample_rate: 48_000,
            audio: None,
            enabled_midi_devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RigEdit {
    Configure(RigConfiguration),
    AddChannel(LiveChannel),
    AddSend(LiveSend),
    SetBinding {
        id: String,
        binding: Option<MidiBinding>,
    },
    SetHardwareInput {
        channel: String,
        inputs: Vec<u32>,
    },
    SetMidiRoute {
        channel: String,
        route: Option<MidiRoute>,
    },
    SetMonitoring {
        channel: String,
        enabled: bool,
    },
    RenameChannel {
        channel: String,
        name: String,
    },
    RouteOutput {
        channel: String,
        output: Option<String>,
    },
    SetSendTap {
        id: String,
        tap: SendTap,
    },
    AssignOutput {
        channel: String,
        ports: Vec<u32>,
    },
    SetChannelColor {
        channel: String,
        rgb: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiRoute {
    pub port_id: String,
    pub port_name: String,
    pub channel: Option<u8>,
}

pub(super) fn midi_route(tx: &Tx<'_>, channel: &str) -> Result<Option<MidiRoute>> {
    let rows = query(
        tx.connection(),
        "SELECT route FROM live_midi_route WHERE channel=?1",
        [text(channel)],
    )?;
    rows.first().map(|r| decode(&r[0])).transpose()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum RigChange {
    Apply(RigEdit),
    RemoveChannel(String),
    RemoveSend(String),
    ClearMonitoring(String),
    RestoreChannel { channel: LiveChannel, position: i64 },
}

fn decode<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T> {
    rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
        .map_err(|_| DocumentError::InvalidDocument)
}

pub(super) fn configuration(tx: &Tx<'_>) -> Result<RigConfiguration> {
    let rows = query(
        tx.connection(),
        "SELECT settings FROM live_configuration WHERE singleton=1",
        [],
    )?;
    if let Some(row) = rows.first() {
        decode(&row[0])
    } else {
        Ok(RigConfiguration::default())
    }
}

fn validate_config(config: &RigConfiguration) -> Result<()> {
    let mut devices = BTreeSet::new();
    if config.name.trim().is_empty()
        || !matches!(
            config.sample_rate,
            44100 | 48000 | 88200 | 96000 | 176400 | 192000
        )
        || config
            .enabled_midi_devices
            .iter()
            .any(|id| id.trim().is_empty() || !devices.insert(id))
        || config.audio.as_ref().is_some_and(|a| {
            !matches!(
                a.backend.as_str(),
                "wasapi" | "asio" | "coreaudio" | "alsa" | "mock"
            ) || !(16..=16384).contains(&a.buffer_size)
                || a.session_sample_rate
                    .is_some_and(|s| s != config.sample_rate)
        })
    {
        return Err(DocumentError::InvalidCommand);
    }
    Ok(())
}

fn validate_binding(tx: &Tx<'_>, binding: &MidiBinding, id: &str) -> Result<()> {
    if binding.id != id
        || id.trim().is_empty()
        || binding.port_id.trim().is_empty()
        || binding.channel > 15
        || binding.number > 127
        || !matches!(
            (&binding.message, &binding.input),
            (MidiMessage::Note, MidiInput::Note)
                | (
                    MidiMessage::ControlChange,
                    MidiInput::Absolute | MidiInput::Relative(_)
                )
        )
        || !matches!(
            &binding.target,
            Field::Channel { .. } | Field::PluginParameter { .. }
        )
        || binding.switch.is_some()
            && !matches!(
                &binding.target,
                Field::Channel {
                    field: ChannelField::Mute | ChannelField::Solo,
                    ..
                }
            )
        || binding
            .transform_profile
            .as_ref()
            .is_some_and(|s| s.trim().is_empty())
    {
        return Err(DocumentError::InvalidCommand);
    }
    check_target(tx, &binding.target)
}

pub(super) fn bindings(tx: &Tx<'_>) -> Result<Vec<MidiBinding>> {
    query(
        tx.connection(),
        "SELECT data FROM live_midi_binding ORDER BY rowid",
        [],
    )?
    .iter()
    .map(|row| decode(&row[0]))
    .collect()
}

fn string(v: &Value) -> Result<&str> {
    v.to_text().ok_or(DocumentError::InvalidDocument)
}
pub(super) fn channels(tx: &Tx<'_>) -> Result<Vec<LiveChannel>> {
    query(
        tx.connection(),
        "SELECT id,name,kind,output FROM live_channel ORDER BY rowid",
        [],
    )?
    .iter()
    .map(|row| {
        Ok(LiveChannel {
            id: string(&row[0])?.into(),
            name: string(&row[1])?.into(),
            kind: ChannelKind::parse(string(&row[2])?)?,
            output: row[3].to_text().map(str::to_owned),
        })
    })
    .collect()
}
pub(super) fn inputs(tx: &Tx<'_>, channel: &str) -> Result<Vec<u32>> {
    let rows = query(
        tx.connection(),
        "SELECT inputs FROM live_hardware_input WHERE channel=?1",
        [text(channel)],
    )?;
    rows.first()
        .map(|r| decode(&r[0]))
        .transpose()
        .map(Option::unwrap_or_default)
}
pub(super) fn sends(tx: &Tx<'_>) -> Result<Vec<LiveSend>> {
    query(
        tx.connection(),
        "SELECT id,source,destination,tap FROM live_send ORDER BY rowid",
        [],
    )?
    .iter()
    .map(|row| {
        let tap = match string(&row[3])? {
            "pre" => SendTap::Pre,
            "post" => SendTap::Post,
            "post-pan" => SendTap::PostPan,
            _ => return Err(DocumentError::InvalidDocument),
        };
        Ok(LiveSend {
            id: string(&row[0])?.into(),
            source: string(&row[1])?.into(),
            destination: string(&row[2])?.into(),
            tap,
        })
    })
    .collect()
}

pub(super) fn check_channel(tx: &Tx<'_>, id: &str) -> Result<()> {
    if query(
        tx.connection(),
        "SELECT 1 FROM live_channel WHERE id=?1",
        [text(id)],
    )?
    .is_empty()
    {
        Err(DocumentError::InvalidCommand)
    } else {
        Ok(())
    }
}
pub(super) fn check_send(tx: &Tx<'_>, id: &str) -> Result<()> {
    if query(
        tx.connection(),
        "SELECT 1 FROM live_send WHERE id=?1",
        [text(id)],
    )?
    .is_empty()
    {
        Err(DocumentError::InvalidCommand)
    } else {
        Ok(())
    }
}

fn check_route(tx: &Tx<'_>, send: &LiveSend) -> Result<()> {
    let channels = channels(tx)?;
    if !channels.iter().any(|c| {
        c.id == send.source && !matches!(c.kind, ChannelKind::Master | ChannelKind::Output)
    }) || !channels.iter().any(|c| {
        c.id == send.destination && matches!(c.kind, ChannelKind::Aux | ChannelKind::Output)
    }) {
        return Err(DocumentError::InvalidCommand);
    }
    let sends = sends(tx)?;
    if sends
        .iter()
        .any(|s| s.source == send.source && s.destination == send.destination)
    {
        return Err(DocumentError::InvalidCommand);
    }
    if crate::plugin_audio::connections(tx, true, None)?
        .can_connect(&send.source, &send.destination)
    {
        Ok(())
    } else {
        Err(DocumentError::InvalidCommand)
    }
}

pub(super) fn monitor_override(tx: &Tx<'_>, id: &str) -> Result<Option<bool>> {
    let row = query(
        tx.connection(),
        "SELECT enabled FROM live_monitor WHERE channel=?1",
        [text(id)],
    )?;
    Ok(row.first().map(|r| r[0].as_int() == Some(1)))
}
pub(super) fn monitoring(tx: &Tx<'_>, id: &str) -> Result<bool> {
    if let Some(n) = monitor_override(tx, id)? {
        return Ok(n);
    }
    Ok(!inputs(tx, id)?.is_empty() || midi_route(tx, id)?.is_some())
}
pub(super) fn output_ports(tx: &Tx<'_>, id: &str) -> Result<Vec<u32>> {
    query(
        tx.connection(),
        "SELECT ports FROM live_output WHERE channel=?1",
        [text(id)],
    )?
    .first()
    .map(|r| decode(&r[0]))
    .transpose()
    .map(Option::unwrap_or_default)
}

pub(super) fn colors(tx: &Tx<'_>) -> Result<std::collections::BTreeMap<String, u32>> {
    query(
        tx.connection(),
        "SELECT channel,rgb FROM live_channel_color",
        [],
    )?
    .into_iter()
    .map(|r| {
        let id = r[0].to_text().ok_or(DocumentError::InvalidDocument)?;
        let n = r[1]
            .as_int()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= 0xffffff)
            .ok_or(DocumentError::InvalidDocument)?;
        Ok((id.to_owned(), n))
    })
    .collect()
}

pub(super) fn compile(tx: &Tx<'_>, edit: &RigEdit) -> Result<(RigChange, RigChange)> {
    let inverse = match edit {
        RigEdit::SetChannelColor { channel, rgb } => {
            if rgb.is_some_and(|v| v > 0xffffff) || !channels(tx)?.iter().any(|c| c.id == *channel)
            {
                return Err(DocumentError::InvalidCommand);
            }
            RigChange::Apply(RigEdit::SetChannelColor {
                channel: channel.clone(),
                rgb: colors(tx)?.get(channel).copied(),
            })
        }
        RigEdit::SetMonitoring {
            channel,
            enabled: _,
        } => {
            if !channels(tx)?.iter().any(|c| {
                &c.id == channel && matches!(c.kind, ChannelKind::Audio | ChannelKind::Instrument)
            }) {
                return Err(DocumentError::InvalidCommand);
            }
            if let Some(enabled) = monitor_override(tx, channel)? {
                RigChange::Apply(RigEdit::SetMonitoring {
                    channel: channel.clone(),
                    enabled,
                })
            } else {
                RigChange::ClearMonitoring(channel.clone())
            }
        }
        RigEdit::RenameChannel { channel, name } => {
            let c = channels(tx)?
                .into_iter()
                .find(|c| &c.id == channel)
                .ok_or(DocumentError::InvalidCommand)?;
            if name.trim().is_empty() {
                return Err(DocumentError::InvalidCommand);
            }
            RigChange::Apply(RigEdit::RenameChannel {
                channel: channel.clone(),
                name: c.name,
            })
        }
        RigEdit::RouteOutput { channel, output } => {
            let all = channels(tx)?;
            let c = all
                .iter()
                .find(|c| {
                    &c.id == channel && !matches!(c.kind, ChannelKind::Master | ChannelKind::Output)
                })
                .ok_or(DocumentError::InvalidCommand)?;
            if let Some(id) = output
                && (!all.iter().any(|c| {
                    &c.id == id && matches!(c.kind, ChannelKind::Output | ChannelKind::Aux)
                }) || !crate::plugin_audio::connections(tx, true, None)?
                    .can_connect(channel, id))
            {
                return Err(DocumentError::InvalidCommand);
            }
            RigChange::Apply(RigEdit::RouteOutput {
                channel: channel.clone(),
                output: c.output.clone(),
            })
        }
        RigEdit::SetSendTap { id, tap: _ } => {
            let se = sends(tx)?
                .into_iter()
                .find(|se| &se.id == id)
                .ok_or(DocumentError::InvalidCommand)?;
            RigChange::Apply(RigEdit::SetSendTap {
                id: id.clone(),
                tap: se.tap,
            })
        }
        RigEdit::AssignOutput { channel, ports } => {
            let all = channels(tx)?;
            if !all
                .iter()
                .any(|c| &c.id == channel && c.kind == ChannelKind::Output)
                || ports.len() > 2
                || ports.iter().any(|n| !(1..=32).contains(n))
                || ports.len() == 2 && ports[0] == ports[1]
            {
                return Err(DocumentError::InvalidCommand);
            }
            for c in all
                .iter()
                .filter(|c| c.kind == ChannelKind::Output && &c.id != channel)
            {
                if output_ports(tx, &c.id)?.iter().any(|n| ports.contains(n)) {
                    return Err(DocumentError::InvalidCommand);
                }
            }
            RigChange::Apply(RigEdit::AssignOutput {
                channel: channel.clone(),
                ports: output_ports(tx, channel)?,
            })
        }
        RigEdit::Configure(config) => {
            validate_config(config)?;
            RigChange::Apply(RigEdit::Configure(configuration(tx)?))
        }
        RigEdit::AddChannel(c) => {
            if c.id.trim().is_empty() || c.name.trim().is_empty() || c.kind == ChannelKind::Master {
                return Err(DocumentError::InvalidCommand);
            }
            let rig = channels(tx)?;
            if c.kind == ChannelKind::Output && c.output.is_some()
                || c.kind != ChannelKind::Output
                    && !rig.iter().any(|target| {
                        Some(target.id.as_str()) == c.output.as_deref()
                            && matches!(target.kind, ChannelKind::Aux | ChannelKind::Output)
                    })
                || c.kind == ChannelKind::Aux
                    && rig.iter().filter(|c| c.kind == ChannelKind::Aux).count() >= 128
            {
                return Err(DocumentError::InvalidCommand);
            }
            RigChange::RemoveChannel(c.id.clone())
        }
        RigEdit::AddSend(send) => {
            if send.id.trim().is_empty() {
                return Err(DocumentError::InvalidCommand);
            }
            check_route(tx, send)?;
            RigChange::RemoveSend(send.id.clone())
        }
        RigEdit::SetHardwareInput {
            channel,
            inputs: next,
        } => {
            if !channels(tx)?
                .iter()
                .any(|c| c.id == *channel && c.kind == ChannelKind::Audio)
                || next.len() > 2
                || next.contains(&0)
                || (next.len() == 2 && next[0] == next[1])
            {
                return Err(DocumentError::InvalidCommand);
            }
            RigChange::Apply(RigEdit::SetHardwareInput {
                channel: channel.clone(),
                inputs: inputs(tx, channel)?,
            })
        }
        RigEdit::SetMidiRoute { channel, route } => {
            if !channels(tx)?
                .iter()
                .any(|c| c.id == *channel && c.kind == ChannelKind::Instrument)
                || route.as_ref().is_some_and(|r| {
                    r.port_id.trim().is_empty() || r.channel.is_some_and(|c| c > 15)
                })
            {
                return Err(DocumentError::InvalidCommand);
            }
            RigChange::Apply(RigEdit::SetMidiRoute {
                channel: channel.clone(),
                route: midi_route(tx, channel)?,
            })
        }
        RigEdit::SetBinding { id, binding } => {
            if id.trim().is_empty() {
                return Err(DocumentError::InvalidCommand);
            }
            if let Some(binding) = binding {
                validate_binding(tx, binding, id)?;
            }
            let rows = query(
                tx.connection(),
                "SELECT data FROM live_midi_binding WHERE id=?1",
                [text(id)],
            )?;
            let old = rows.first().map(|row| decode(&row[0])).transpose()?;
            RigChange::Apply(RigEdit::SetBinding {
                id: id.clone(),
                binding: old,
            })
        }
    };
    Ok((RigChange::Apply(edit.clone()), inverse))
}

pub(super) fn apply(tx: &Tx<'_>, change: &RigChange) -> Result<()> {
    let c = tx.connection();
    match change {
        RigChange::Apply(RigEdit::SetChannelColor { channel, rgb }) => {
            query(
                c,
                "DELETE FROM live_channel_color WHERE channel=?1",
                [text(channel)],
            )?;
            if let Some(rgb) = rgb {
                query(
                    c,
                    "INSERT INTO live_channel_color VALUES(?1,?2)",
                    [text(channel), Value::from_i64(i64::from(*rgb))],
                )?;
            }
        }
        RigChange::Apply(RigEdit::SetMonitoring { channel, enabled }) => {
            query(
                c,
                "INSERT OR REPLACE INTO live_monitor VALUES(?1,?2)",
                [text(channel), Value::from_i64(i64::from(*enabled))],
            )?;
        }
        RigChange::ClearMonitoring(id) => {
            query(c, "DELETE FROM live_monitor WHERE channel=?1", [text(id)])?;
        }
        RigChange::RestoreChannel { channel, position } => {
            apply(tx, &RigChange::Apply(RigEdit::AddChannel(channel.clone())))?;
            query(
                c,
                "UPDATE live_channel SET rowid=?2 WHERE id=?1",
                [text(&channel.id), Value::from_i64(*position)],
            )?;
        }
        RigChange::Apply(RigEdit::RenameChannel { channel, name }) => {
            query(
                c,
                "UPDATE live_channel SET name=?2 WHERE id=?1",
                [text(channel), text(name.trim())],
            )?;
        }
        RigChange::Apply(RigEdit::RouteOutput { channel, output }) => {
            query(
                c,
                "UPDATE live_channel SET output=?2 WHERE id=?1",
                [
                    text(channel),
                    output.as_deref().map(text).unwrap_or(Value::Null),
                ],
            )?;
        }
        RigChange::Apply(RigEdit::SetSendTap { id, tap }) => {
            query(
                c,
                "UPDATE live_send SET tap=?2 WHERE id=?1",
                [text(id), text(tap.name())],
            )?;
        }
        RigChange::Apply(RigEdit::AssignOutput { channel, ports }) => {
            query(
                c,
                "DELETE FROM live_output WHERE channel=?1",
                [text(channel)],
            )?;
            if !ports.is_empty() {
                query(
                    c,
                    "INSERT INTO live_output VALUES(?1,?2)",
                    [text(channel), blob(&encode(ports)?)?],
                )?;
            }
        }
        RigChange::Apply(RigEdit::Configure(config)) => {
            query(c, "DELETE FROM live_configuration WHERE singleton=1", [])?;
            query(
                c,
                "INSERT INTO live_configuration VALUES(1,?1)",
                [blob(&encode(config)?)?],
            )?;
        }
        RigChange::Apply(RigEdit::AddChannel(channel)) => {
            query(
                c,
                "INSERT INTO live_channel VALUES(?1,?2,?3,?4)",
                [
                    text(&channel.id),
                    text(&channel.name),
                    text(channel.kind.name()),
                    channel.output.as_deref().map(text).unwrap_or(Value::Null),
                ],
            )?;
        }
        RigChange::Apply(RigEdit::AddSend(send)) => {
            query(
                c,
                "INSERT INTO live_send VALUES(?1,?2,?3,?4)",
                [
                    text(&send.id),
                    text(&send.source),
                    text(&send.destination),
                    text(send.tap.name()),
                ],
            )?;
        }
        RigChange::Apply(RigEdit::SetMidiRoute { channel, route }) => {
            query(
                c,
                "DELETE FROM live_midi_route WHERE channel=?1",
                [text(channel)],
            )?;
            if let Some(r) = route {
                query(
                    c,
                    "INSERT INTO live_midi_route VALUES(?1,?2)",
                    [text(channel), blob(&encode(r)?)?],
                )?;
            }
        }
        RigChange::Apply(RigEdit::SetBinding { id, binding }) => {
            query(c, "DELETE FROM live_midi_binding WHERE id=?1", [text(id)])?;
            if let Some(binding) = binding {
                query(
                    c,
                    "INSERT INTO live_midi_binding VALUES(?1,?2)",
                    [text(id), blob(&encode(binding)?)?],
                )?;
            }
        }
        RigChange::Apply(RigEdit::SetHardwareInput { channel, inputs }) => {
            query(
                c,
                "DELETE FROM live_hardware_input WHERE channel=?1",
                [text(channel)],
            )?;
            if !inputs.is_empty() {
                query(
                    c,
                    "INSERT INTO live_hardware_input VALUES(?1,?2)",
                    [text(channel), blob(&encode(inputs)?)?],
                )?;
            }
        }
        RigChange::RemoveChannel(id) => {
            query(
                c,
                "DELETE FROM live_channel_color WHERE channel=?1",
                [text(id)],
            )?;
            query(c, "DELETE FROM live_monitor WHERE channel=?1", [text(id)])?;
            query(c, "DELETE FROM live_channel WHERE id=?1", [text(id)])?;
        }
        RigChange::RemoveSend(id) => {
            query(c, "DELETE FROM live_send WHERE id=?1", [text(id)])?;
        }
    }
    Ok(())
}
