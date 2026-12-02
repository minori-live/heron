use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use heron_dsp_runtime::{
    protocol::{
        BounceChannelMode, BounceDither, BounceEncoding, BounceJobState, BounceNormalization,
        BounceOutputRenderRequest, ControlCommand, ControlResult, LiveMixerGraph,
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
    let active = signal(false);
    let cancelled = signal(false);
    view()
        .flex_row()
        .gap_2()
        .child(action("Bounce output", move || {
            if session.busy.get_untracked() {
                return;
            }
            let Some(state) = session.state.get_untracked() else {
                return;
            };
            let session = session.clone();
            session.busy.set(true);
            session.tasks.spawn(async move {
                let result = async {
                    let selected = pick_save_path(
                        SaveDialog::new()
                            .title(crate::i18n::message("Bounce output"))
                            .file_name("Mix.wav")
                            .filter(FileFilter::new("WAV, FLAC or MP3", ["wav", "flac", "mp3"])),
                    )
                    .await?;
                    let Some(path) = selected else {
                        return Ok(String::new());
                    };
                    active.set(true);
                    cancelled.set(false);
                    render(&session, &state, path, cancelled).await
                }
                .await;
                session
                    .status
                    .set(result.unwrap_or_else(|error: String| error));
                active.set(false);
                session.busy.set(false);
            });
        }))
        .child(dynamic(move || {
            active
                .get()
                .then(|| action("Cancel bounce", move || cancelled.set(true)))
        }))
}

fn encoding(path: &Path) -> Result<BounceEncoding, String> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" => Ok(BounceEncoding::WavFloat),
        "flac" => Ok(BounceEncoding::Flac {
            bits: 24,
            compression: 5,
            dither: BounceDither::Off,
        }),
        "mp3" => Ok(BounceEncoding::Mp3Cbr { kbps: 320 }),
        _ => Err("Choose a WAV, FLAC or MP3 destination".into()),
    }
}

fn end_frame(graph: &LiveMixerGraph) -> Result<u64, String> {
    let tempo = TempoMap::new(
        graph.tempo_events.clone(),
        graph.time_signature_events.clone(),
    )
    .map_err(|e| e.to_string())?;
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
    state: &Snapshot,
    destination: PathBuf,
    cancelled: Signal<bool>,
) -> Result<String, String> {
    let encoding = encoding(&destination)?;
    let playback = super::freeze::playback(state)?;
    let state = playback.as_ref();
    let graph = arrangement::graph(state, arrangement::PROJECT_SAMPLE_RATE)?;
    let end_frame = end_frame(&graph)?;
    let output_channel_id = graph
        .channels
        .iter()
        .find(|c| c.kind == "output")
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
        target_sample_rate: graph.sample_rate,
        graph,
        output_channel_id,
        start_frame: 0,
        end_frame,
        channel_mode: BounceChannelMode::Stereo,
        include_tail: true,
        encoding,
        normalization: BounceNormalization::Off,
        scratch_path: path_string(&staging.path().join("scratch"))?,
        encoded_path: path_string(&encoded)?,
    };
    let doc = session
        .document
        .borrow()
        .clone()
        .ok_or("Open a Studio document")?;
    let mut rack = session
        .rack
        .prepare(
            &session.audio,
            &doc,
            state,
            request.target_sample_rate,
            operation.clone(),
        )
        .await?;
    request.graph.plugins = std::mem::take(&mut rack.plugins);
    let bounce = run_job(session, request, cancelled).await;
    session.rack.retire(&session.audio, &mut rack).await?;
    if !bounce? {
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
