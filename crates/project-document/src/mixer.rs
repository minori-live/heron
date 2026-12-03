use heron_project_storage::{StorageTransaction, Value};

use crate::catalog::{self, Operation, query, record, record_values, text};
use crate::{DocumentError, Result, StudioDocument};

impl StudioDocument {
    /// Surface gestures update the working document without adding one Undo entry per MIDI packet.
    pub fn adjust_midi_control(
        &mut self,
        preview: &heron_dsp_runtime::protocol::MixerParameterPreview,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let id = &preview.id;
        let value = preview.value;
        let (column, sql_value) = match preview.parameter.as_str() {
            "gainDb" if (-90.0..=12.).contains(&value) => ("gain_db", Value::from_f64(value)),
            "pan" if (-1.0..=1.).contains(&value) => ("pan", Value::from_f64(value)),
            "muted" | "soloed" if value == 0. || value == 1. => (
                preview.parameter.as_str(),
                Value::from_i64(i64::from(value != 0.)),
            ),
            _ => return Err(DocumentError::InvalidCommand),
        };
        if preview.target != "channel" {
            return Err(DocumentError::InvalidCommand);
        }
        self.mixer_edit("midi-control",&[id.as_bytes(),column.as_bytes(),&value.to_le_bytes()],expected,op,|tx,_|{
            let updated=query(tx.connection(),&format!("UPDATE mixer_channel SET {column}=?1 WHERE visible=1 AND id=?2 RETURNING id"),[sql_value,text(id)])?;
            if updated.is_empty(){return Err(DocumentError::InvalidCommand);}
            Ok(())
        })
    }
    pub(super) fn mixer_edit(
        &mut self,
        kind: &str,
        fields: &[&[u8]],
        expected: i64,
        op: &str,
        apply: impl FnOnce(&StorageTransaction<'_>, i64) -> Result<()>,
    ) -> Result<i64> {
        let digest = catalog::request_digest(kind.as_bytes(), expected, fields);
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            match catalog::operation(&tx, op, expected, &digest)? {
                Operation::Replay(revision) => Ok(revision),
                Operation::Apply(revision) => {
                    apply(&tx, revision)?;
                    catalog::commit(tx, op, &digest, revision)
                }
            }
        })
    }

    pub fn add_channel(
        &mut self,
        id: &str,
        name: &str,
        kind: &str,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if name.trim().is_empty()
            || id.is_empty()
            || !matches!(kind, "audio" | "instrument" | "aux" | "output")
        {
            return Err(DocumentError::InvalidCommand);
        }
        self.mixer_edit("add-channel", &[id.as_bytes(),name.as_bytes(),kind.as_bytes()], expected, op, |tx,revision| {
            if !query(tx.connection(),"SELECT 1 FROM mixer_channel WHERE id=?1",[text(id)])?.is_empty(){
                return Err(DocumentError::InvalidCommand);
            }
            let input_bus=if kind=="aux"{
                let rows=query(tx.connection(),"SELECT COALESCE(MAX(input_bus),-1)+2 FROM mixer_channel",[])?;
                let bus=rows.first().and_then(|row|row.first()).and_then(Value::as_int).ok_or(DocumentError::InvalidDocument)?;
                if bus>255{return Err(DocumentError::InvalidCommand)}
                Value::from_i64(bus)
            }else{Value::Null};
            query(tx.connection(),"INSERT INTO mixer_channel(id,name,kind,sort_order,gain_db,output_id,input_bus) VALUES (?1,?2,?3,(SELECT MAX(sort_order)+1 FROM mixer_channel),0,CASE WHEN ?3='output' THEN NULL ELSE (SELECT id FROM mixer_channel WHERE kind='output' AND visible=1 ORDER BY sort_order LIMIT 1) END,?4)",
                [text(id),text(name),text(kind),input_bus])?;
            if matches!(kind, "audio" | "instrument") {
                crate::track_order::insert(tx, id, kind)?;
            }
            if kind=="output"{
                let used=crate::mixer_settings::occupied_outputs(tx.connection(),id)?;
                let first=(1..32).step_by(2).find(|lane|!used.contains(lane)).ok_or(DocumentError::InvalidCommand)?;
                crate::mixer_settings::restore(tx.connection(),&text("strip-hardware"),&text(id),&Value::from_i64(first))?;
            }
            record(tx.connection(),revision,"channel",id,0.0,1.0)
        })
    }

    pub fn set_pan(&mut self, id: &str, value: f64, expected: i64, op: &str) -> Result<i64> {
        if !(-1.0..=1.0).contains(&value) {
            return Err(DocumentError::InvalidCommand);
        }
        self.set_channel_control(id, Control::Pan(value), expected, op)
    }

    pub fn set_muted(&mut self, id: &str, value: bool, expected: i64, op: &str) -> Result<i64> {
        self.set_channel_control(id, Control::Muted(value), expected, op)
    }

    pub fn set_soloed(&mut self, id: &str, value: bool, expected: i64, op: &str) -> Result<i64> {
        self.set_channel_control(id, Control::Soloed(value), expected, op)
    }

    fn set_channel_control(
        &mut self,
        id: &str,
        control: Control,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let (field, value, index, update) = match control {
            Control::Pan(v) => (
                "pan",
                Value::from_f64(v),
                0,
                "UPDATE mixer_channel SET pan=?1 WHERE id=?2",
            ),
            Control::Muted(v) => (
                "muted",
                Value::from_i64(i64::from(v)),
                1,
                "UPDATE mixer_channel SET muted=?1 WHERE id=?2",
            ),
            Control::Soloed(v) => (
                "soloed",
                Value::from_i64(i64::from(v)),
                2,
                "UPDATE mixer_channel SET soloed=?1 WHERE id=?2",
            ),
        };
        self.mixer_edit(
            field,
            &[id.as_bytes(), &value.as_float().to_le_bytes()],
            expected,
            op,
            |tx, revision| {
                let rows = query(
                    tx.connection(),
                    "SELECT pan,muted,soloed FROM mixer_channel WHERE id=?1 AND visible=1",
                    [text(id)],
                )?;
                let old = rows
                    .first()
                    .and_then(|row| row.get(index))
                    .ok_or(DocumentError::InvalidCommand)?;
                record_values(
                    tx.connection(),
                    revision,
                    field,
                    id,
                    old.clone(),
                    value.clone(),
                )?;
                query(tx.connection(), update, [value, text(id)])?;
                Ok(())
            },
        )
    }

    pub fn set_output(&mut self, id: &str, target: &str, expected: i64, op: &str) -> Result<i64> {
        // Keep the v1 command digest so existing operation receipts remain replayable.
        self.mixer_edit(
            "route",
            &[id.as_bytes(), target.as_bytes()],
            expected,
            op,
            |tx, rev| {
                crate::mixer_routes::apply_route(
                    tx,
                    rev,
                    crate::RouteOwner::Channel,
                    id,
                    target,
                    None,
                )
            },
        )
    }
}

enum Control {
    Pan(f64),
    Muted(bool),
    Soloed(bool),
}
