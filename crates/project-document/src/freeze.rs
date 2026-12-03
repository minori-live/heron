//! A freeze publishes an immutable render and a reversible channel reference
//! in the same transaction. Original clips and plug-in envelopes stay editable.
use crate::{
    Asset, AudioClip, DocumentError, Result, StudioDocument,
    audio_import::ImportControl,
    catalog::{asset, blob, query, record_values, text},
    midi::MusicalArrangement,
    studio_plugins::StudioPlugin,
};
use heron_dsp_runtime::protocol::TrackFreezeMode;
use heron_project_storage::StorageTransaction;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreezeSource {
    pub channel: String,
    pub mode: TrackFreezeMode,
    pub start_frame: i64,
    pub fingerprint: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenTrack {
    pub source: FreezeSource,
    pub asset: Asset,
}

/// Fader, pan and sends follow the freeze tap and stay live. A source-only
/// bounce also leaves effect inserts live.
pub fn fingerprint(
    channel: &str,
    mode: TrackFreezeMode,
    clips: &[AudioClip],
    music: &MusicalArrangement,
    plugins: &[StudioPlugin],
) -> Result<[u8; 32]> {
    let audio: Vec<_> = clips
        .iter()
        .filter(|c| c.placement.channel_id == channel)
        .collect();
    let midi: Vec<_> = music
        .midi_clips
        .iter()
        .filter(|c| c.channel_id == channel)
        .collect();
    let slots: Vec<_> = plugins
        .iter()
        .filter(|p| {
            p.slot.channel == channel
                && p.enabled
                && (mode == TrackFreezeMode::PreFader || p.slot.instrument)
        })
        .map(|p| (&p.slot, p.state_id))
        .collect();
    struct HashWriter(Sha256);
    impl std::io::Write for HashWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut hash = HashWriter(Sha256::new());
    rmp_serde::encode::write(
        &mut hash,
        &(
            mode,
            audio,
            midi,
            slots,
            &music.tempo_events,
            &music.time_signature_events,
        ),
    )
    .map_err(std::io::Error::other)?;
    Ok(hash.0.finalize().into())
}

type Stored = Option<(FreezeSource, String)>;

pub fn sidechain_sources(
    channel: &str,
    mode: TrackFreezeMode,
    channels: &[crate::Channel],
    sends: &[crate::sends::StudioSend],
    slots: &[StudioPlugin],
) -> std::collections::BTreeSet<String> {
    sidechain_sources_with_routes(
        channel,
        mode,
        channels,
        sends,
        slots,
        &crate::RouteFormats::default(),
    )
}
pub fn sidechain_sources_with_routes(
    channel: &str,
    mode: TrackFreezeMode,
    channels: &[crate::Channel],
    sends: &[crate::StudioSend],
    slots: &[StudioPlugin],
    formats: &crate::RouteFormats,
) -> std::collections::BTreeSet<String> {
    let mut graph = crate::plugin_audio::Connections::default();
    for ch in channels {
        if let Some(target) = &ch.output_id {
            for dest in crate::route_consumers(
                target,
                formats.outputs.get(&ch.id).copied().unwrap_or(false),
                channels,
            ) {
                graph.add(&ch.id, &dest.id);
            }
        }
    }
    for send in sends {
        if send.settings.enabled {
            for dest in crate::route_consumers(
                &send.target,
                formats.sends.get(&send.id).copied().unwrap_or(false),
                channels,
            ) {
                graph.add(&send.source, &dest.id);
            }
        }
    }
    let mut tapped = Vec::new();
    for p in slots.iter().filter(|p| p.enabled) {
        for bus in &p.slot.audio.buses {
            if let Some(src) = &bus.source_channel_id {
                graph.add(src, &p.slot.channel);
                if p.slot.channel == channel
                    && (mode == TrackFreezeMode::PreFader || p.slot.instrument)
                {
                    tapped.push(src.clone());
                }
            }
        }
    }
    graph.upstream(tapped)
}

pub(super) fn publish(
    tx: &StorageTransaction<'_>,
    revision: i64,
    channel: &str,
    render: Option<(&FreezeSource, &Asset)>,
) -> Result<()> {
    let conn = tx.connection();
    if query(
        conn,
        "SELECT 1 FROM mixer_channel WHERE id=?1 AND kind IN ('audio','instrument') AND visible=1",
        [text(channel)],
    )?
    .is_empty()
    {
        return Err(DocumentError::InvalidCommand);
    }
    let packed =
        |v: &Stored| blob(&rmp_serde::to_vec(v).map_err(|_| DocumentError::InvalidCommand)?);
    let old = query(
        conn,
        "SELECT settings FROM track_freeze WHERE channel_id=?1",
        [text(channel)],
    )?
    .into_iter()
    .next()
    .and_then(|r| r.into_iter().next())
    .unwrap_or(packed(&None)?);
    let new = packed(&render.map(|(source, media)| (source.clone(), media.id.clone())))?;
    record_values(conn, revision, "freeze", channel, old, new.clone())?;
    query(
        conn,
        "INSERT OR REPLACE INTO track_freeze(settings,channel_id) VALUES (?1,?2)",
        [new, text(channel)],
    )?;
    Ok(())
}

impl StudioDocument {
    pub fn freeze_track(
        &mut self,
        source: &FreezeSource,
        rendered: &Path,
        expected: i64,
        op: &str,
        control: &ImportControl,
    ) -> Result<()> {
        if source.start_frame < 0 {
            return Err(DocumentError::InvalidCommand);
        }
        self.import_media(rendered, expected, op, control, Some(source))
            .map(|_| ())
    }

    pub fn unfreeze_track(&mut self, channel: &str, expected: i64, op: &str) -> Result<i64> {
        self.mixer_edit(
            "unfreeze",
            &[channel.as_bytes()],
            expected,
            op,
            |tx, revision| publish(tx, revision, channel, None),
        )
    }

    pub fn frozen_tracks(&self) -> Result<Vec<FrozenTrack>> {
        let tx = self.working.db().read_transaction()?;
        let rows = query(
            tx.connection(),
            "SELECT f.channel_id,f.settings FROM track_freeze f JOIN mixer_channel c ON c.id=f.channel_id WHERE c.visible=1 ORDER BY f.channel_id",
            [],
        )?;
        let mut tracks = Vec::new();
        for row in rows {
            let [channel, value] = row.as_slice() else {
                return Err(DocumentError::InvalidDocument);
            };
            let settings: Stored =
                rmp_serde::from_slice(value.to_blob().ok_or(DocumentError::InvalidDocument)?)
                    .map_err(|_| DocumentError::InvalidDocument)?;
            if let Some((source, id)) = settings {
                if Some(source.channel.as_str()) != channel.to_text() || source.start_frame < 0 {
                    return Err(DocumentError::InvalidDocument);
                }
                let rows = query(
                    tx.connection(),
                    "SELECT id,name,media_oid,media_digest,sample_rate,channels,frame_count FROM asset WHERE id=?1",
                    [text(&id)],
                )?;
                tracks.push(FrozenTrack {
                    source,
                    asset: asset(&tx, rows.first().ok_or(DocumentError::InvalidDocument)?)?,
                });
            }
        }
        Ok(tracks)
    }
}
