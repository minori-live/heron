use super::{
    DocumentError, Result, StudioDocument,
    catalog::{query, record_values, text},
};
use heron_project_storage::Value;
use std::collections::BTreeMap;
mod delete;
pub(crate) use delete::{restore_removed, visible_channels};
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MixerSettings {
    pub colors: BTreeMap<String, u32>,
    /// First one-based hardware lane in the stereo output pair.
    pub hardware: BTreeMap<String, u16>,
}
#[derive(Clone, Copy)]
pub enum StripSetting {
    Color(u32),
    Hardware(u16),
}
pub(super) fn occupied_outputs(
    c: &std::sync::Arc<heron_project_storage::Connection>,
    exclude: &str,
) -> Result<Vec<i64>> {
    query(c,"SELECT COALESCE(s.value,1) FROM mixer_channel o LEFT JOIN mixer_strip_setting s ON s.kind='strip-hardware' AND s.id=o.id WHERE o.visible=1 AND o.kind='output' AND o.id!=?1",[text(exclude)])?.iter().map(|r|r[0].as_int().ok_or(DocumentError::InvalidDocument)).collect()
}
impl StudioDocument {
    pub fn mixer_settings(&self) -> Result<MixerSettings> {
        let tx = self.working.db().read_transaction()?;
        let mut result = MixerSettings::default();
        for row in query(
            tx.connection(),
            "SELECT kind,id,value FROM mixer_strip_setting",
            [],
        )? {
            let id = row[1]
                .to_text()
                .ok_or(DocumentError::InvalidDocument)?
                .to_owned();
            let value = row[2].as_int().ok_or(DocumentError::InvalidDocument)?;
            match row[0].to_text() {
                Some("strip-color") => {
                    result.colors.insert(
                        id,
                        u32::try_from(value).map_err(|_| DocumentError::InvalidDocument)?,
                    );
                }
                Some("strip-hardware") => {
                    result.hardware.insert(
                        id,
                        u16::try_from(value).map_err(|_| DocumentError::InvalidDocument)?,
                    );
                }
                _ => return Err(DocumentError::InvalidDocument),
            }
        }
        Ok(result)
    }
    pub fn set_strip_setting(
        &mut self,
        id: &str,
        setting: StripSetting,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let (kind, value) = match setting {
            StripSetting::Color(c) if c <= 0xffffff => ("strip-color", i64::from(c)),
            StripSetting::Hardware(first) if (1..32).contains(&first) && first % 2 == 1 => {
                ("strip-hardware", i64::from(first))
            }
            _ => return Err(DocumentError::InvalidCommand),
        };
        self.mixer_edit(
            kind,
            &[id.as_bytes(), &value.to_le_bytes()],
            expected,
            op,
            |tx, revision| {
                let c = tx.connection();
                let valid = query(
                    c,
                    "SELECT kind FROM mixer_channel WHERE id=?1 AND visible=1",
                    [text(id)],
                )?;
                let channel = valid
                    .first()
                    .and_then(|r| r[0].to_text())
                    .ok_or(DocumentError::InvalidCommand)?;
                if kind == "strip-hardware"
                    && (channel != "output" || occupied_outputs(c, id)?.contains(&value))
                {
                    return Err(DocumentError::InvalidCommand);
                }
                let before = query(
                    c,
                    "SELECT value FROM mixer_strip_setting WHERE kind=?1 AND id=?2",
                    [text(kind), text(id)],
                )?;
                let old = before.first().and_then(|r| r[0].as_int()).unwrap_or(-1);
                let new = Value::from_i64(value);
                restore(c, &text(kind), &text(id), &new)?;
                record_values(c, revision, kind, id, Value::from_i64(old), new)
            },
        )
    }
}
pub(crate) fn restore(
    c: &std::sync::Arc<heron_project_storage::Connection>,
    kind: &Value,
    id: &Value,
    value: &Value,
) -> Result<()> {
    if value.as_int() == Some(-1) {
        query(
            c,
            "DELETE FROM mixer_strip_setting WHERE kind=?1 AND id=?2",
            [kind.clone(), id.clone()],
        )?;
    } else {
        query(
            c,
            "INSERT OR REPLACE INTO mixer_strip_setting(kind,id,value) VALUES(?1,?2,?3)",
            [kind.clone(), id.clone(), value.clone()],
        )?;
    }
    Ok(())
}
