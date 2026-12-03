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

pub(super) fn restore_split(
    conn: &std::sync::Arc<turso_core::Connection>,
    right: &Value,
    saved: &Value,
    redo: bool,
) -> Result<()> {
    let bytes = saved.to_blob().ok_or(DocumentError::InvalidDocument)?;
    let (left, placement): (String, AudioPlacement) =
        rmp_serde::from_slice(bytes).map_err(|_| DocumentError::InvalidDocument)?;
    query(
        conn,
        "UPDATE audio_clip_region SET settings=?1 WHERE clip_id=?2",
        [blob(&placement.bytes()?)?, text(&left)],
    )?;
    query(
        conn,
        "UPDATE audio_clip SET visible=?1 WHERE id=?2",
        [Value::from_i64(i64::from(redo)), right.clone()],
    )?;
    Ok(())
}

impl StudioDocument {
    pub fn split_audio_region(
        &mut self,
        id: &str,
        frame: i64,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.mixer_edit(
            "split-region",
            &[id.as_bytes(), &frame.to_le_bytes()],
            expected,
            op,
            |tx, revision| {
                let conn = tx.connection();
                let rows = query(conn, &format!("{SELECT_REGION} AND c.id=?1"), [text(id)])?;
                let (clip, _) = decode(rows.first().ok_or(DocumentError::InvalidCommand)?)?;
                let rate = query(conn, "SELECT sample_rate FROM asset WHERE id=?1", [text(&clip.asset_id)])?;
                let rate = rate.first().and_then(|row| row.first()).and_then(Value::as_int)
                    .and_then(|n| u64::try_from(n).ok()).ok_or(DocumentError::InvalidDocument)?;
                let previous = &clip.placement;
                let distance = frame.checked_sub(previous.start_frame)
                    .and_then(|v| u64::try_from(v).ok()).ok_or(DocumentError::InvalidCommand)?;
                let length = u64::try_from(u128::from(distance) * u128::from(rate) / 48_000)
                    .map_err(|_| DocumentError::InvalidCommand)?;
                if length == 0 || length >= previous.length {
                    return Err(DocumentError::InvalidCommand);
                }
                let mut left = previous.clone();
                left.length = length;
                left.fade_in = left.fade_in.min(length);
                left.fade_out = 0;
                let mut right = previous.clone();
                right.start_frame = frame;
                right.source_offset += length;
                right.length -= length;
                right.fade_in = 0;
                right.fade_out = right.fade_out.min(right.length);
                query(conn, "INSERT INTO audio_clip(id,asset_id,channel_id,start_frame) VALUES (?1,?2,?3,?4)",
                    [text(op), text(&clip.asset_id), text(&right.channel_id), Value::from_i64(frame)])?;
                for (key, placement) in [(id, &left), (op, &right)] {
                    query(conn, "INSERT OR REPLACE INTO audio_clip_region(settings,clip_id) VALUES (?1,?2)",
                        [blob(&placement.bytes()?)?, text(key)])?;
                }
                let entry = |placement: &AudioPlacement| {
                    let bytes = rmp_serde::to_vec(&(id, placement)).map_err(|_| DocumentError::InvalidCommand)?;
                    blob(&bytes)
                };
                record_values(conn, revision, "audio-split", op, entry(previous)?, entry(&left)?)
            },
        )
    }
    pub fn clips(&self) -> Result<Vec<AudioClip>> {
        let tx = self.working.db().read_transaction()?;
        let mut clips = query(tx.connection(), SELECT_REGION, [])?
            .iter()
            .map(|row| decode(row).map(|(c, _)| c))
            .collect::<Result<Vec<_>>>()?;
        let channels = crate::mixer_settings::visible_channels(tx.connection())?;
        clips.retain(|clip| channels.contains(&clip.placement.channel_id));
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

impl StudioDocument {
    pub fn paste_audio_region(
        &mut self,
        asset: &str,
        p: &AudioPlacement,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let settings = p.bytes()?;
        self.mixer_edit("paste-audio-region",&[asset.as_bytes(),&settings],expected,op,|tx,rev|{
            let conn=tx.connection();let rows=query(conn,"SELECT a.frame_count FROM asset a,mixer_channel c WHERE a.id=?1 AND c.id=?2 AND a.visible=1 AND c.visible=1 AND c.kind='audio'",[text(asset),text(&p.channel_id)])?;
            if !rows.first().and_then(|r|r[0].as_int()).is_some_and(|n|p.fits(n as u64)){return Err(DocumentError::InvalidCommand);}
            query(conn,"INSERT INTO audio_clip(id,asset_id,channel_id,start_frame) VALUES(?1,?2,?3,?4)",[text(op),text(asset),text(&p.channel_id),Value::from_i64(p.start_frame)])?;
            query(conn,"INSERT INTO audio_clip_region(clip_id,settings) VALUES(?1,?2)",[text(op),blob(&settings)?])?;
            record(conn,rev,"clip",op,0.,1.)
        })
    }
}
