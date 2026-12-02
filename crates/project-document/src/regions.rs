use crate::{
    DocumentError, Result, StudioDocument,
    catalog::{blob, query, record, record_values, text},
};
use heron_project_storage::Value;
use serde::{Deserialize, Serialize};

/// The timeline uses 48 kHz project frames. Trim points and fades use source
/// frames so a region ending at the last sample survives device-rate changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioPlacement {
    pub channel_id: String,
    pub start_frame: i64,
    pub source_offset: u64,
    pub length: u64,
    pub fade_in: u64,
    pub fade_out: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AudioClip {
    pub id: String,
    pub asset_id: String,
    #[serde(flatten)]
    pub placement: AudioPlacement,
}

const SELECT_REGION: &str = "SELECT c.id,c.asset_id,c.channel_id,c.start_frame,a.frame_count,r.settings
    FROM audio_clip c JOIN asset a ON a.id=c.asset_id LEFT JOIN audio_clip_region r ON r.clip_id=c.id
    WHERE c.visible=1";

fn decode(row: &[Value]) -> Result<(AudioClip, u64)> {
    let [id, asset, channel, start, frames, settings] = row else {
        return Err(DocumentError::InvalidDocument);
    };
    let string = |v: &Value| {
        v.to_text()
            .map(str::to_owned)
            .ok_or(DocumentError::InvalidDocument)
    };
    let frames = frames
        .as_int()
        .and_then(|v| u64::try_from(v).ok())
        .ok_or(DocumentError::InvalidDocument)?;
    let placement = match settings {
        Value::Null => AudioPlacement {
            channel_id: string(channel)?,
            start_frame: start.as_int().ok_or(DocumentError::InvalidDocument)?,
            source_offset: 0,
            length: frames,
            fade_in: 0,
            fade_out: 0,
        },
        value => rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
            .map_err(|_| DocumentError::InvalidDocument)?,
    };
    if !placement.fits(frames) {
        return Err(DocumentError::InvalidDocument);
    }
    Ok((
        AudioClip {
            id: string(id)?,
            asset_id: string(asset)?,
            placement,
        },
        frames,
    ))
}

impl AudioPlacement {
    fn fits(&self, frames: u64) -> bool {
        self.start_frame >= 0
            && self.length > 0
            && self
                .source_offset
                .checked_add(self.length)
                .is_some_and(|end| end <= frames)
            && self.fade_in <= self.length
            && self.fade_out <= self.length
    }
    fn bytes(&self) -> Result<Vec<u8>> {
        rmp_serde::to_vec(self).map_err(|_| DocumentError::InvalidCommand)
    }
}

impl StudioDocument {
    pub fn clips(&self) -> Result<Vec<AudioClip>> {
        let tx = self.working.db().read_transaction()?;
        let mut clips = query(tx.connection(), SELECT_REGION, [])?
            .iter()
            .map(|row| decode(row).map(|(c, _)| c))
            .collect::<Result<Vec<_>>>()?;
        clips.sort_by(|a, b| {
            (a.placement.start_frame, &a.id).cmp(&(b.placement.start_frame, &b.id))
        });
        Ok(clips)
    }

    pub fn edit_audio_region(
        &mut self,
        clip: &str,
        placement: &AudioPlacement,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let bytes = placement.bytes()?;
        self.mixer_edit(
            "audio-region",
            &[clip.as_bytes(), &bytes],
            expected,
            op,
            |tx, revision| {
                let conn = tx.connection();
                let rows = query(conn, &format!("{SELECT_REGION} AND c.id=?1"), [text(clip)])?;
                let (previous, frames) =
                    decode(rows.first().ok_or(DocumentError::InvalidCommand)?)?;
                if !placement.fits(frames)
                    || query(
                        conn,
                        "SELECT id FROM mixer_channel WHERE id=?1 AND kind='audio' AND visible=1",
                        [text(&placement.channel_id)],
                    )?
                    .is_empty()
                {
                    return Err(DocumentError::InvalidCommand);
                }
                record_values(
                    conn,
                    revision,
                    "audio-region",
                    clip,
                    blob(&previous.placement.bytes()?)?,
                    blob(&bytes)?,
                )?;
                query(
                    conn,
                    "INSERT OR REPLACE INTO audio_clip_region(settings,clip_id) VALUES (?1,?2)",
                    [blob(&bytes)?, text(clip)],
                )?;
                Ok(())
            },
        )
    }

    pub fn remove_audio_region(&mut self, clip: &str, expected: i64, op: &str) -> Result<i64> {
        self.mixer_edit(
            "remove-region",
            &[clip.as_bytes()],
            expected,
            op,
            |tx, revision| {
                let conn = tx.connection();
                if query(
                    conn,
                    "SELECT id FROM audio_clip WHERE id=?1 AND visible=1",
                    [text(clip)],
                )?
                .is_empty()
                {
                    return Err(DocumentError::InvalidCommand);
                }
                record(conn, revision, "clip", clip, 1.0, 0.0)?;
                query(
                    conn,
                    "UPDATE audio_clip SET visible=0 WHERE id=?1",
                    [text(clip)],
                )?;
                Ok(())
            },
        )
    }
}
