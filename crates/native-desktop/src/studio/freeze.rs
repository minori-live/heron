use super::{Edit, Session, Snapshot};
use crate::{app::action, arrangement};
use heron_dsp_runtime::{
    protocol::{
        BounceJobState, ControlCommand, ControlResult, LiveMixerGraph, TrackFreezeMode,
        TrackFreezeRenderRequest,
    },
    tempo::TempoMap,
};
use heron_project_document::{
    AudioClip, AudioPlacement,
    audio_import::ImportControl,
    freeze::{FreezeSource, fingerprint},
};
use nsh_core::prelude::*;
use std::{borrow::Cow, rc::Rc, sync::Arc, time::Duration};

#[cfg(test)]
mod tests;

pub(super) fn playback(state: &Snapshot) -> Result<Cow<'_, Snapshot>, String> {
    let mut playback = Cow::Borrowed(state);
    for track in &state.freezes {
        let source = &track.source;
        if track_fingerprint(state, &source.channel, source.mode)? != source.fingerprint {
            continue;
        }
        let result = playback.to_mut();
        result
            .clips
            .retain(|c| c.placement.channel_id != source.channel);
        result
            .musical
            .midi_clips
            .retain(|c| c.channel_id != source.channel);
        result.plugins.retain(|p| {
            p.slot.channel != source.channel
                || (source.mode == TrackFreezeMode::SourceOnly && !p.slot.instrument)
        });
        if !result.assets.iter().any(|a| a.id == track.asset.id) {
            result.assets.push(track.asset.clone());
        }
        result.clips.push(AudioClip {
            id: format!("freeze:{}", source.channel),
            asset_id: track.asset.id.clone(),
            placement: AudioPlacement {
                channel_id: source.channel.clone(),
                start_frame: source.start_frame,
                source_offset: 0,
                length: track.asset.frame_count,
                fade_in: 0,
                fade_out: 0,
            },
        });
    }
    Ok(playback)
}

fn track_fingerprint(
    state: &Snapshot,
    channel: &str,
    mode: TrackFreezeMode,
) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    let content = |id: &str, mode| {
        fingerprint(id, mode, &state.clips, &state.musical, &state.plugins)
            .map_err(|e| e.to_string())
    };
    let own = content(channel, mode)?;
    let sources = heron_project_document::freeze::sidechain_sources_with_routes(
        channel,
        mode,
        &state.channels,
        &state.sends,
        &state.plugins,
        &state.route_formats,
    );
    if sources.is_empty() {
        return Ok(own);
    }
    let mut hash = Sha256::new();
    hash.update(own);
    for ch in state.channels.iter().filter(|c| sources.contains(&c.id)) {
        let bytes = serde_json::to_vec(&(
            &ch.id,
            &ch.output_id,
            state.route_formats.outputs.get(&ch.id),
            ch.input_bus,
            ch.bus_stereo,
            ch.gain_db,
            ch.pan,
            ch.muted,
            content(&ch.id, TrackFreezeMode::PreFader)?,
        ))
        .map_err(|e| e.to_string())?;
        hash.update(bytes);
    }
    for send in state.sends.iter().filter(|s| {
        sources.contains(&s.source)
            && heron_project_document::route_consumers(
                &s.target,
                state
                    .route_formats
                    .sends
                    .get(&s.id)
                    .copied()
                    .unwrap_or(false),
                &state.channels,
            )
            .iter()
            .any(|c| sources.contains(&c.id))
    }) {
        hash.update(
            serde_json::to_vec(&(send, state.route_formats.sends.get(&send.id)))
                .map_err(|e| e.to_string())?,
        );
    }
    Ok(hash.finalize().into())
}

fn source_range(graph: &LiveMixerGraph, channel: &str) -> Result<(u64, u64), String> {
    let tempo = TempoMap::new(
        graph.tempo_events.clone(),
        graph.time_signature_events.clone(),
    )
    .map_err(|e| e.to_string())?;
    let (mut first, mut last) = (u64::MAX, 0);
    for c in graph.clips.iter().filter(|c| c.channel_id == channel) {
        first = first.min(
            c.start_frame
                .try_into()
                .map_err(|_| "Invalid clip position")?,
        );
        last = last.max(
            c.start_frame
                .checked_add(c.length_frames)
                .and_then(|x| x.try_into().ok())
                .ok_or("Invalid clip end")?,
        );
    }
    for c in graph.midi_clips.iter().filter(|c| c.channel_id == channel) {
        let end = c
            .start_tick
            .checked_add(c.length_ticks)
            .ok_or("Invalid MIDI clip end")?;
        first = first.min(
            tempo
                .tick_to_frame(c.start_tick, graph.sample_rate)
                .map_err(|e| e.to_string())?,
        );
        last = last.max(
            tempo
                .tick_to_frame(end, graph.sample_rate)
                .map_err(|e| e.to_string())?,
        );
    }
    if first >= last {
        return Err(crate::i18n::message(
            "Place a clip on the selected track first",
        ));
    }
    Ok((first, last))
}

async fn render_job(
    session: &Session,
    request: TrackFreezeRenderRequest,
    cancelled: Signal<bool>,
) -> Result<bool, String> {
    let id = request.operation_id.clone();
    let status = || ControlCommand::TrackFreezeStatus {
        operation_id: id.clone(),
    };
    let mut command = ControlCommand::StartTrackFreeze {
        request: Box::new(request),
    };
    let mut cancel_sent = false;
    loop {
        let reply = match session.audio.request(command).await {
            Ok(reply) => reply,
            Err(initial) => session.audio.request(status()).await.map_err(|_| initial)?,
        };
        let ControlResult::TrackFreeze { status: job } = reply else {
            return Err("Unexpected freeze response".into());
        };
        if job.operation_id != id {
            return Err("Unexpected freeze operation".into());
        }
        match job.state {
            BounceJobState::Completed => return Ok(true),
            BounceJobState::Cancelled => return Ok(false),
            BounceJobState::Failed => {
                return Err(job.error.unwrap_or_else(|| "Freeze failed".into()));
            }
            BounceJobState::Running => session.status.set(format!(
                "{}  {} / {}",
                crate::i18n::message("Freezing track"),
                job.completed_units,
                job.total_units
            )),
        }
        timer(Duration::from_millis(80)).await;
        command = if cancelled.get_untracked() && !cancel_sent {
            cancel_sent = true;
            ControlCommand::CancelTrackFreeze {
                operation_id: id.clone(),
            }
        } else {
            status()
        };
    }
}

async fn freeze(
    session: &Session,
    channel: String,
    mode: TrackFreezeMode,
    cancelled: Signal<bool>,
    control: Arc<ImportControl>,
) -> Result<(), String> {
    let doc = session
        .document
        .borrow()
        .clone()
        .ok_or("Open a Studio document")?;
    let state = session
        .capture_plugins(
            &doc,
            session
                .state
                .get_untracked()
                .ok_or("Open a Studio document")?,
        )
        .await?;
    let mut graph = arrangement::graph(&state, arrangement::PROJECT_SAMPLE_RATE)?;
    let keys = heron_project_document::freeze::sidechain_sources_with_routes(
        &channel,
        mode,
        &state.channels,
        &state.sends,
        &state.plugins,
        &state.route_formats,
    );
    let (first, last) = source_range(&graph, &channel)?;
    graph
        .clips
        .retain(|c| c.channel_id == channel || keys.contains(&c.channel_id));
    graph
        .midi_clips
        .retain(|c| c.channel_id == channel || keys.contains(&c.channel_id));
    graph.sends.retain(|s| keys.contains(&s.source_channel_id));
    let source = FreezeSource {
        fingerprint: track_fingerprint(&state, &channel, mode)?,
        mode,
        channel: channel.clone(),
        start_frame: first.try_into().map_err(|_| "Invalid freeze position")?,
    };
    let mut selected = state.clone();
    selected.plugins.retain(|p| {
        keys.contains(&p.slot.channel)
            || (p.slot.channel == channel
                && (mode == TrackFreezeMode::PreFader || p.slot.instrument))
    });
    let staging = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = staging.path().join("Freeze.wav");
    let output_path = path
        .to_str()
        .ok_or("The engine requires a Unicode freeze path")?
        .into();
    let operation_id = session.next_operation();
    let graph_revision = state
        .revision
        .try_into()
        .map_err(|_| "Invalid document revision")?;
    let mut rack = session
        .rack
        .prepare(
            &session.audio,
            &doc,
            &selected,
            graph.sample_rate,
            operation_id.clone(),
        )
        .await?;
    graph.plugins = std::mem::take(&mut rack.plugins);
    let result = render_job(
        session,
        TrackFreezeRenderRequest {
            operation_id,
            graph_revision,
            graph,
            channel_id: channel,
            mode,
            start_frame: first,
            end_frame: last,
            output_path,
        },
        cancelled,
    )
    .await;
    session.rack.retire(&session.audio, &mut rack).await?;
    if !result? || cancelled.get_untracked() {
        return Err(crate::i18n::message("Freeze cancelled"));
    }
    let updated = doc
        .edit(
            Edit::Freeze {
                source,
                path,
                control,
            },
            &state,
            session.next_operation(),
        )
        .await?;
    session.state.set(Some(updated.clone()));
    if session.deployed.get() {
        session.deploy(&doc, &updated).await?
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Job {
    active: Signal<bool>,
    cancelled: Signal<bool>,
    control: Rc<std::cell::RefCell<Option<Arc<ImportControl>>>>,
}
impl Job {
    pub(super) fn new() -> Self {
        Self {
            active: signal(false),
            cancelled: signal(false),
            control: Default::default(),
        }
    }
    pub(super) fn start(&self, session: Rc<Session>, channel: String, mode: TrackFreezeMode) {
        if !session.update_idle() {
            return;
        }
        let control = Arc::new(ImportControl::default());
        self.control.replace(Some(control.clone()));
        self.cancelled.set(false);
        self.active.set(true);
        session.busy.set(true);
        let job = self.clone();
        session.tasks.spawn(async move {
            let result = freeze(&session, channel, mode, job.cancelled, control).await;
            session.status.set(result.err().unwrap_or_default());
            job.control.replace(None);
            job.active.set(false);
            session.busy.set(false);
        });
    }
    pub(super) fn cancel(&self) {
        self.cancelled.set(true);
        if let Some(control) = self.control.borrow().as_ref() {
            control.cancel();
        }
    }
}
pub(super) fn panel(session: Rc<Session>) -> impl IntoElement {
    dynamic(move || {
        let channel = session.selected.get();
        let frozen = session.state.with(|s| {
            s.as_ref()
                .is_some_and(|s| s.freezes.iter().any(|f| f.source.channel == channel))
        });
        let mut row = view().flex_row().gap_2();
        if session.freeze_job.active.get() {
            let job = session.freeze_job.clone();
            return row.child(action("Cancel freeze", move || job.cancel()));
        }
        for (label, mode) in [
            ("Freeze pre-fader", TrackFreezeMode::PreFader),
            ("Freeze source only", TrackFreezeMode::SourceOnly),
        ] {
            let s = session.clone();
            let id = channel.clone();
            row = row.child(action(label, move || {
                s.freeze_job.start(s.clone(), id.clone(), mode)
            }));
        }
        if frozen {
            let s = session.clone();
            row = row.child(action("Unfreeze track", move || {
                s.edit(Edit::Unfreeze(channel.clone()))
            }));
        }
        row
    })
}
