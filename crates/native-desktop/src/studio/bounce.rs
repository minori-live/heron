mod settings;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use heron_dsp_runtime::{
    protocol::{
        BounceJobPhase, BounceJobState, BounceOutputRenderRequest, ControlCommand, ControlResult,
    },
    tempo::TempoMap,
};
use nsh_core::{
    file_dialog::{FileFilter, SaveDialog},
    prelude::*,
};

use super::Session;
use crate::{
    app::dialog,
    arrangement,
    document::Snapshot,
    i18n::{formatted, message},
};
use heron_native_ui::palette;

pub fn panel(session: Rc<Session>) -> impl IntoElement {
    let expanded = session.panels.export;
    let (rate, outputs, maximum) = session.state.with_untracked(|state| {
        let Some(state) = state else {
            return (48_000, Vec::new(), 1);
        };
        let outputs = state
            .channels
            .iter()
            .filter(|c| c.kind == "output")
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        (
            state.configuration.sample_rate,
            outputs,
            settings::maximum_bar(state),
        )
    });
    let settings = settings::Settings::new(rate, session.selected.get_untracked(), maximum);
    let targets = outputs.clone();
    let title = move || {
        formatted(
            "Bounce {output}",
            &[("output", settings.output_name(&targets))],
        )
    };
    let cancelled = session.cancel_bounce;
    let active = session.bouncing;
    let busy = session.busy;
    let status = session.status;
    let pending = signal(false);
    let error = signal(String::new());
    let dismiss = move || {
        if !pending.get_untracked() && !active.get_untracked() {
            expanded.set(false);
        }
    };
    let start = move || {
        if busy.get_untracked() {
            return;
        }
        let Some(state) = session.state.get_untracked() else {
            return;
        };
        let export = match settings.read() {
            Ok(v) => v,
            Err(e) => {
                error.set(e);
                return;
            }
        };
        error.set(String::new());
        pending.set(true);
        busy.set(true);
        let session = session.clone();
        session.tasks.spawn(async move {
            let result = choose_and_render(&session, state, export).await;
            active.set(false);
            busy.set(false);
            // The operation belongs to the session. Its dialog may have been
            // replaced while the platform picker or the render was running.
            let mounted = pending.try_set(false);
            match result {
                Ok(Some(destination)) => {
                    status.set(formatted(
                        "Exported {path}",
                        &[("path", destination.display().to_string())],
                    ));
                    if mounted {
                        expanded.set(false);
                    }
                }
                Ok(None) => {}
                Err(reason) => {
                    error.try_set(reason.clone());
                    status.set(reason);
                }
            }
        });
    };

    let content = view()
        .gap(px(14.))
        .disabled(move || active.get() || pending.get())
        .child(settings.form(outputs, dismiss))
        .child(when(
            move || error.with(|s| !s.is_empty()),
            move || {
                text(move || error.get())
                    .text_size(px(12.))
                    .text_color(|| rgb(palette().danger))
                    .accessibility_live_region(|| nsh_core::LiveRegion::Assertive)
            },
        ));
    let footer = when(
        move || active.get(),
        move || {
            dialog::actions()
                .child(
                    text(move || status.get())
                        .flex_1()
                        .text_size(px(12.))
                        .text_color(|| rgb(palette().text)),
                )
                .child(
                    dialog::secondary("Cancel bounce", move || cancelled.set(true))
                        .disabled(move || cancelled.get()),
                )
        },
    )
    .otherwise(move || {
        let start = start.clone();
        dialog::actions()
            .child(dialog::secondary("Cancel", dismiss).disabled(move || pending.get()))
            .child(
                when(
                    move || pending.get(),
                    || dialog::primary("Starting bounce", || {}).disabled(true),
                )
                .otherwise(move || {
                    dialog::primary("Choose location & bounce", start.clone())
                        .disabled(move || busy.get() || !settings.valid_range())
                }),
            )
    });
    dialog::form(
        dialog::Header {
            title,
            category: "Offline export",
            description: message(
                "Render this output faster than real time. Playback stops during the exclusive export.",
            ),
        },
        608.,
        move || pending.get() || active.get(),
        dismiss,
        content,
        Some(footer.into_element()),
    )
}

async fn choose_and_render(
    session: &Session,
    state: Snapshot,
    export: settings::Export,
) -> Result<Option<PathBuf>, String> {
    let extension = export.extension();
    let Some(path) = pick_save_path(
        SaveDialog::new()
            .title(message("Bounce output"))
            .file_name(format!("Mix.{extension}"))
            .filter(FileFilter::new(extension.to_uppercase(), [extension])),
    )
    .await?
    else {
        return Ok(None);
    };
    if !path
        .extension()
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(extension))
    {
        return Err(formatted(
            "Choose a .{extension} destination",
            &[("extension", extension.to_owned())],
        ));
    }
    session.status.set(message("Preparing offline bounce"));
    session.bouncing.set(true);
    session.cancel_bounce.set(false);
    render(session, state, path, session.cancel_bounce, export).await
}

async fn render(
    session: &Session,
    state: Snapshot,
    destination: PathBuf,
    cancelled: Signal<bool>,
    export: settings::Export,
) -> Result<Option<PathBuf>, String> {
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
        tempo
            .tick_to_frame(graph.project_end_tick, graph.sample_rate)
            .map_err(|e| e.to_string())?,
        export.bars,
    )
    .map_err(|error| message(&error))?;
    let output_channel_id = graph
        .channels
        .iter()
        .find(|c| c.kind == "output" && c.id == export.output)
        .ok_or_else(|| message("No output channel"))?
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
        session.status.set(message("Bounce cancelled"));
        return Ok(None);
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
    Ok(Some(destination))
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
            BounceJobState::Running => {
                let phase = message(match status.phase {
                    BounceJobPhase::Preparing => "Preparing offline bounce",
                    BounceJobPhase::Rendering => "Rendering offline",
                    BounceJobPhase::Analyzing => "Analyzing peaks",
                    BounceJobPhase::Encoding => "Encoding audio",
                });
                session.status.set(if status.total_units == 0 {
                    phase
                } else {
                    let fraction = status.completed_units.min(status.total_units) as f64
                        / status.total_units as f64;
                    format!("{phase}  {:.0}%", fraction * 100.)
                });
            }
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
