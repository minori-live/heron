mod settings;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use heron_dsp_runtime::{
    protocol::{
        BounceJobState, BounceOutputRenderRequest, ControlCommand, ControlResult, LiveMixerGraph,
    },
    tempo::TempoMap,
};
use nsh_core::{
    file_dialog::{FileFilter, SaveDialog},
    prelude::*,
};

use super::Session;
use crate::{app::action, arrangement, document::Snapshot};

pub fn panel(session: Rc<Session>) -> impl IntoElement {
    let expanded = session.panels.export;
    let settings = settings::Settings::new(
        session
            .state
            .with_untracked(|s| s.as_ref().map_or(48_000, |v| v.configuration.sample_rate)),
        session.selected.get_untracked(),
    );
    let form_session = session.clone();
    let cancelled = session.cancel_bounce;
    let active = session.bouncing;
    view()
        .gap_2()
        .child(action("Bounce output", move || {
            expanded.set(!expanded.get_untracked())
        }))
        .child(when(
            move || expanded.get(),
            move || {
                let state = form_session.state.get_untracked()?;
                Some(
                    settings.form(
                        state
                            .channels
                            .into_iter()
                            .filter(|c| c.kind == "output")
                            .map(|c| (c.id, c.name))
                            .collect(),
                    ),
                )
            },
        ))
        .child(dynamic(move || {
            let session = session.clone();
            expanded.get().then(|| {
                action("Export audio", move || {
                    if session.busy.get_untracked() {
                        return;
                    }
                    let Some(state) = session.state.get_untracked() else {
                        return;
                    };
                    let export = match settings.read() {
                        Ok(v) => v,
                        Err(e) => {
                            session.status.set(e);
                            return;
                        }
                    };
                    let session = session.clone();
                    session.busy.set(true);
                    session.tasks.spawn(async move {
                        let result = async {
                            let extension = export.extension();
                            let selected = pick_save_path(
                                SaveDialog::new()
                                    .title(crate::i18n::message("Bounce output"))
                                    .file_name(format!("Mix.{extension}"))
                                    .filter(FileFilter::new(extension.to_uppercase(), [extension])),
                            )
                            .await?;
                            let Some(path) = selected else {
                                return Ok(String::new());
                            };
                            if !path
                                .extension()
                                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(extension))
                            {
                                return Err(format!("Choose a .{extension} destination"));
                            }
                            active.set(true);
                            cancelled.set(false);
                            render(&session, state, path, cancelled, export).await
                        }
                        .await;
                        session
                            .status
                            .set(result.unwrap_or_else(|error: String| error));
                        active.set(false);
                        session.busy.set(false);
                    });
                })
            })
        }))
}

fn end_frame(graph: &LiveMixerGraph, tempo: &TempoMap) -> Result<u64, String> {
    let mut end = 0;
    for clip in &graph.clips {
        let stop = clip
            .start_frame
            .checked_add(clip.length_frames)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or("Invalid audio clip position")?;
        end = end.max(stop);
    }
    for clip in &graph.midi_clips {
        let tick = clip
            .start_tick
            .checked_add(clip.length_ticks)
            .ok_or("Invalid MIDI clip position")?;
        end = end.max(
            tempo
                .tick_to_frame(tick, graph.sample_rate)
                .map_err(|e| e.to_string())?,
        );
    }
    if end == 0 {
        return Err("Place a clip before bouncing the arrangement".into());
    }
    Ok(end)
}

async fn render(
    session: &Session,
    state: Snapshot,
    destination: PathBuf,
    cancelled: Signal<bool>,
    export: settings::Export,
) -> Result<String, String> {
    let doc = session
        .document
        .borrow()
        .clone()
        .ok_or("Open a Studio document")?;
    let captured = session.capture_plugins(&doc, state).await?;
    let playback = super::freeze::playback(&captured)?;
    let state = playback.as_ref();
    let graph = arrangement::graph(state, arrangement::PROJECT_SAMPLE_RATE)?;
    let tempo = TempoMap::new(
        graph.tempo_events.clone(),
        graph.time_signature_events.clone(),
    )
    .map_err(|e| e.to_string())?;
    let range = settings::frames(
        &tempo,
        graph.sample_rate,
        end_frame(&graph, &tempo)?,
        export.bars,
    )?;
    let output_channel_id = graph
        .channels
        .iter()
        .find(|c| c.kind == "output" && c.id == export.output)
        .ok_or("No output channel")?
        .id
        .clone();
    let dir = destination
        .parent()
        .ok_or("Invalid output directory")?
        .to_owned();
    let staging = tempfile::tempdir_in(dir).map_err(|e| e.to_string())?;
    let encoded = staging.path().join("rendered");
    let path_string = |p: &Path| {
        p.to_str()
            .map(str::to_owned)
            .ok_or("The audio engine requires a Unicode export path")
    };
    let operation = session.next_operation();
    let mut request = BounceOutputRenderRequest {
        operation_id: operation.clone(),
        graph_revision: state
            .revision
            .try_into()
            .map_err(|_| "Invalid document revision")?,
        target_sample_rate: export.rate,
        graph,
        output_channel_id,
        start_frame: range.start,
        end_frame: range.end,
        channel_mode: export.mode,
        include_tail: export.tail,
        encoding: export.encoding,
        normalization: export.normalization,
        scratch_path: path_string(&staging.path().join("scratch"))?,
        encoded_path: path_string(&encoded)?,
    };
    let mut rack = session
        .rack
        .prepare(
            &session.audio,
            &doc,
            state,
            request.graph.sample_rate,
            operation.clone(),
        )
        .await?;
    request.graph.plugins = std::mem::take(&mut rack.plugins);
    let bounce = run_job(session, request, cancelled).await;
    session.rack.retire(&session.audio, &mut rack).await?;
    if !bounce? || cancelled.get_untracked() {
        return Ok("Bounce cancelled".into());
    }
    let target = destination.clone();
    blocking(move || -> std::io::Result<()> {
        // Rendering and encoding only touch the staging directory. The user's
        // destination changes once the entire output has been flushed.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&encoded)?
            .sync_all()?;
        tempfile::TempPath::try_from_path(encoded)?
            .persist(&target)
            .map_err(|e| e.error)?;
        #[cfg(unix)]
        std::fs::File::open(target.parent().expect("validated destination"))?.sync_all()?;
        drop(staging);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(format!("Exported {}", destination.display()))
}

async fn run_job(
    session: &Session,
    request: BounceOutputRenderRequest,
    cancelled: Signal<bool>,
) -> Result<bool, String> {
    let operation = request.operation_id.clone();
    let mut command = ControlCommand::StartBounceOutput {
        request: Box::new(request),
    };
    let mut cancellation_sent = false;
    loop {
        let reply = match session.audio.request(command).await {
            Ok(reply) => reply,
            Err(request_error) => session
                .audio
                .request(ControlCommand::BounceOutputStatus {
                    operation_id: operation.clone(),
                })
                .await
                .map_err(|_| request_error)?,
        };
        let ControlResult::BounceOutput { status } = reply else {
            return Err("Unexpected bounce response".into());
        };
        if status.operation_id != operation {
            return Err("Unexpected bounce operation".into());
        }
        match status.state {
            BounceJobState::Completed => return Ok(true),
            BounceJobState::Cancelled => return Ok(false),
            BounceJobState::Failed => {
                return Err(status.error.unwrap_or_else(|| "Bounce failed".into()));
            }
            BounceJobState::Running => session.status.set(format!(
                "{:?}  {} / {}",
                status.phase, status.completed_units, status.total_units
            )),
        }
        timer(Duration::from_millis(100)).await;
        command = if cancelled.get_untracked() && !cancellation_sent {
            cancellation_sent = true;
            ControlCommand::CancelBounceOutput {
                operation_id: operation.clone(),
            }
        } else {
            ControlCommand::BounceOutputStatus {
                operation_id: operation.clone(),
            }
        };
    }
}
