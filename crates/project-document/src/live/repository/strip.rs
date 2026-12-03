use super::*;
use crate::live::{
    ChannelKind, RigEdit,
    rig::{self, RigChange},
};

type Change = (Mutation, Mutation);

fn clear_target(
    tx: &Tx<'_>,
    changes: &mut Vec<Change>,
    matches: impl Fn(&Field) -> bool,
) -> Result<()> {
    for layer in layers(tx)? {
        for (field, stored) in hierarchy::local_fields(tx, &layer.id)? {
            if !matches(&field) {
                continue;
            }
            if layer.kind != "project" {
                return Err(DocumentError::LiveOverrides(layer.name));
            }
            let make = |value| Mutation::Field {
                layer: layer.id.clone(),
                field: field.clone(),
                value,
            };
            changes.push((make(None), make(Some(stored))));
        }
    }
    for binding in rig::bindings(tx)? {
        if matches(&binding.target) {
            push_rig(
                tx,
                changes,
                RigEdit::SetBinding {
                    id: binding.id,
                    binding: None,
                },
            )?;
        }
    }
    Ok(())
}
fn push_rig(tx: &Tx<'_>, changes: &mut Vec<Change>, edit: RigEdit) -> Result<()> {
    let (forward, back) = rig::compile(tx, &edit)?;
    changes.push((Mutation::Rig(forward), Mutation::Rig(back)));
    Ok(())
}

fn remove_send(tx: &Tx<'_>, changes: &mut Vec<Change>, id: &str) -> Result<()> {
    let send = rig::sends(tx)?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or(DocumentError::InvalidCommand)?;
    clear_target(
        tx,
        changes,
        |f| matches!(f,Field::SendLevelDb{id:target}|Field::SendEnabled{id:target} if target==id),
    )?;
    changes.push((
        Mutation::Rig(RigChange::RemoveSend(id.into())),
        Mutation::Rig(RigChange::Apply(RigEdit::AddSend(send))),
    ));
    Ok(())
}

fn remove_plugin(tx: &Tx<'_>, changes: &mut Vec<Change>, id: &str) -> Result<()> {
    let rows = query(
        tx.connection(),
        "SELECT channel,slot,locator,role FROM live_plugin WHERE id=?1",
        [text(id)],
    )?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    clear_target(
        tx,
        changes,
        |f| matches!(f,Field::PluginParameter{id:target,..}|Field::PluginEnabled{id:target}|Field::PluginState{id:target} if target==id),
    )?;
    let routing = crate::plugin_audio::read(tx, id)?;
    if !routing.is_default() {
        changes.push((
            Mutation::PluginAudio {
                id: id.into(),
                audio: Default::default(),
            },
            Mutation::PluginAudio {
                id: id.into(),
                audio: routing,
            },
        ));
    }
    changes.push((
        Mutation::RemovePlugin(id.into()),
        Mutation::Plugin {
            id: id.into(),
            channel: string(&row[0])?,
            slot: u32::try_from(row[1].as_int().ok_or(DocumentError::InvalidDocument)?)
                .map_err(|_| DocumentError::InvalidDocument)?,
            locator: rmp_serde::from_slice(row[2].to_blob().ok_or(DocumentError::InvalidDocument)?)
                .map_err(|_| DocumentError::InvalidDocument)?,
            instrument: row[3].to_text() == Some("instrument"),
        },
    ));
    Ok(())
}

fn remove_channel(tx: &Tx<'_>, changes: &mut Vec<Change>, id: &str) -> Result<()> {
    let all = rig::channels(tx)?;
    let channel = all
        .iter()
        .find(|c| c.id == id)
        .ok_or(DocumentError::InvalidCommand)?;
    if channel.kind == ChannelKind::Master
        || channel.kind == ChannelKind::Output
            && all.iter().filter(|c| c.kind == ChannelKind::Output).count() == 1
    {
        return Err(DocumentError::InvalidCommand);
    }
    clear_target(
        tx,
        changes,
        |f| matches!(f,Field::Channel{id:target,..} if target==id),
    )?;
    for send in rig::sends(tx)?
        .into_iter()
        .filter(|s| s.source == id || s.destination == id)
    {
        remove_send(tx, changes, &send.id)?;
    }
    for other in &all {
        if other.output.as_deref() == Some(id) {
            let out = all
                .iter()
                .find(|c| c.id != id && c.kind == ChannelKind::Output)
                .map(|c| c.id.clone());
            push_rig(
                tx,
                changes,
                RigEdit::RouteOutput {
                    channel: other.id.clone(),
                    output: out,
                },
            )?;
        }
    }
    let slots = query(tx.connection(), "SELECT id,channel FROM live_plugin", [])?;
    for slot in slots {
        let slot_id = string(&slot[0])?;
        if slot[1].to_text() == Some(id) {
            remove_plugin(tx, changes, &slot_id)?;
        } else {
            let mut audio = crate::plugin_audio::read(tx, &slot_id)?;
            let old = audio.clone();
            for bus in &mut audio.buses {
                if bus.source_channel_id.as_deref() == Some(id) {
                    bus.source_channel_id = None;
                }
            }
            if audio != old {
                changes.push((
                    Mutation::PluginAudio {
                        id: slot_id.clone(),
                        audio,
                    },
                    Mutation::PluginAudio {
                        id: slot_id,
                        audio: old,
                    },
                ));
            }
        }
    }
    if rig::colors(tx)?.contains_key(id) {
        push_rig(
            tx,
            changes,
            RigEdit::SetChannelColor {
                channel: id.into(),
                rgb: None,
            },
        )?;
    }
    if let Some(enabled) = rig::monitor_override(tx, id)? {
        let setting = Mutation::Rig(RigChange::Apply(RigEdit::SetMonitoring {
            channel: id.into(),
            enabled,
        }));
        changes.push((setting.clone(), setting));
    }
    match channel.kind {
        ChannelKind::Audio => push_rig(
            tx,
            changes,
            RigEdit::SetHardwareInput {
                channel: id.into(),
                inputs: vec![],
            },
        )?,
        ChannelKind::Instrument => push_rig(
            tx,
            changes,
            RigEdit::SetMidiRoute {
                channel: id.into(),
                route: None,
            },
        )?,
        ChannelKind::Output => push_rig(
            tx,
            changes,
            RigEdit::AssignOutput {
                channel: id.into(),
                ports: vec![],
            },
        )?,
        _ => {}
    }
    let position = only_number(&query(
        tx.connection(),
        "SELECT rowid FROM live_channel WHERE id=?1",
        [text(id)],
    )?)?;
    changes.push((
        Mutation::Rig(RigChange::RemoveChannel(id.into())),
        Mutation::Rig(RigChange::RestoreChannel {
            channel: channel.clone(),
            position,
        }),
    ));
    Ok(())
}

fn swap_plugins(tx: &Tx<'_>, id: &str, other: &str) -> Result<Vec<Change>> {
    let rows = query(
        tx.connection(),
        "SELECT a.slot,b.slot FROM live_plugin a JOIN live_plugin b ON a.channel=b.channel AND a.role='effect' AND b.role='effect' WHERE a.id=?1 AND b.id=?2 AND a.id!=b.id",
        [text(id), text(other)],
    )?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    let (a, b) = (
        row[0].as_int().ok_or(DocumentError::InvalidDocument)?,
        row[1].as_int().ok_or(DocumentError::InvalidDocument)?,
    );
    let position = |id: &str, position| Mutation::PluginPosition {
        id: id.into(),
        position,
    };
    Ok(vec![
        (position(id, -1), position(id, a)),
        (position(other, a), position(other, b)),
        (position(id, b), position(id, -1)),
    ])
}

pub(super) fn compile(tx: &Tx<'_>, edit: &LiveEdit) -> Result<Option<Vec<Change>>> {
    let mut changes = Vec::new();
    match edit {
        LiveEdit::RemoveSend { id } => remove_send(tx, &mut changes, id)?,
        LiveEdit::RemovePlugin { id } => remove_plugin(tx, &mut changes, id)?,
        LiveEdit::RemoveChannel { id } => remove_channel(tx, &mut changes, id)?,
        LiveEdit::MovePlugin { id, other } => changes = swap_plugins(tx, id, other)?,
        _ => return Ok(None),
    }
    Ok(Some(changes))
}
