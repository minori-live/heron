use super::{
    action, dialog,
    settings::{form_row, settings_choice, small_action},
};
use crate::{audio::AudioSession, i18n::message, preferences::options::Options};
use nsh_core::{file_dialog::OpenDialog, prelude::*};
use std::sync::Arc;

fn save(status: Signal<String>, value: &Options) -> bool {
    if let Err(e) = value.save() {
        status.set(e.to_string());
        return false;
    }
    status.set(message("Saved"));
    true
}
fn numbers(
    label: &'static str,
    list: std::ops::RangeInclusive<usize>,
    selected: Option<usize>,
    apply: impl Fn(Option<usize>) + 'static,
) -> impl IntoElement {
    let mut options = vec![("auto".into(), message("Automatic"))];
    options.extend(list.map(|n| (n.to_string(), n.to_string())));
    settings_choice(
        false,
        message(label),
        options,
        selected.map_or_else(|| "auto".into(), |n| n.to_string()),
        move |s| apply(s.parse().ok()),
    )
}
pub(super) fn engine(audio: Arc<AudioSession>, status: Signal<String>) -> impl IntoElement {
    let value = signal(Options::read().unwrap_or_default());
    let resolved = audio.host.resolved_config();
    let controls = dynamic(move || {
        let v = value.get();
        let a = v.workers;
        let b = v.blocking_threads;
        view()
            .child(form_row(
                "Async worker threads",
                "Runs protocol, engine, background I/O and telemetry tasks. VST3 stays thread-affine.",
                numbers("Worker threads", 1..=8, a, move |a| value.update(|v| v.workers = a)),
            ))
            .child(form_row(
                "Blocking thread ceiling",
                "Caps plug-in loading, file I/O and other controlled blocking jobs.",
                numbers("Blocking threads", 2..=16, b, move |b| value.update(|v| v.blocking_threads = b)),
            ))
    });
    view()
        .gap(px(12.))
        .child(
            text(format!(
                "{} / {} · {}",
                resolved.worker_threads,
                resolved.max_blocking_threads,
                message("Active threads")
            ))
            .text_size(px(9.)),
        )
        .child(controls)
        .child(
            dialog::actions().child(small_action("Save for next launch", true, move || {
                save(status, &value.get_untracked());
            })),
        )
}
pub(super) fn recording(
    studio: std::rc::Rc<crate::studio::Session>,
    status: Signal<String>,
) -> impl IntoElement {
    let v = signal(Options::read().unwrap_or_default());
    let tasks = studio.tasks;
    let swap = small_action("Browse…", false, move || {
        tasks.spawn(async move {
            match pick_paths(OpenDialog::folders().title(message("Swap directory"))).await {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        v.update(|v| v.swap = Some(path));
                    }
                }
                Ok(None) => {}
                Err(e) => status.set(e),
            }
        })
    });
    let budget = dynamic(move || {
        let current = v.get();
        let n = current.latency_budget_ms.unwrap_or(5);
        settings_choice(
            false,
            message("Low-latency plug-in budget"),
            (0..=50)
                .map(|ms| (format!("{ms}"), format!("{ms} ms")))
                .collect(),
            n.to_string(),
            move |s| v.update(|p| p.latency_budget_ms = s.parse().ok()),
        )
    });
    let monitoring = dynamic(move || {
        action(
            format!(
                "{} · {}",
                message("Software monitoring"),
                message(if v.get().software_monitoring.unwrap_or(true) {
                    "On"
                } else {
                    "Off"
                })
            ),
            move || {
                v.update(|v| v.software_monitoring = Some(!v.software_monitoring.unwrap_or(true)))
            },
        )
    });
    let monitoring = view().gap(px(8.)).child(monitoring).child(super::welcome::copy(
        "Use headphones or mute direct monitoring on the audio interface. Open speakers can create loud feedback.",
        9.,
    ));
    view()
        .child(form_row(
            "Swap directory",
            "Half-finished recordings and recoverable source BWF files live here.",
            view()
                .gap_2()
                .child(
                    text(move || {
                        v.get()
                            .swap
                            .or_else(data_dir)
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    })
                    .text_size(px(9.))
                    .font_family("Cascadia Mono")
                    .p(px(11.))
                    .bg(|| rgb(heron_native_ui::palette().daw_surface))
                    .rounded(px(10.)),
                )
                .child(swap),
        ))
        .child(form_row(
            "Low-latency plug-in budget",
            "Maximum declared plug-in latency allowed on a live monitoring main path before eligible effects are temporarily bypassed.",
            budget,
        ))
        .child(form_row(
            "Final bit depth",
            "Swap is always float32. Integer output is dithered once after resampling.",
            dynamic(move || {
                use heron_project_document::takes::RecordingPrecision::{Float32, Pcm16, Pcm24};
                let available = [
                    ("float32", "32-bit float", Float32),
                    ("pcm24", "24-bit PCM", Pcm24),
                    ("pcm16", "16-bit PCM", Pcm16),
                ];
                let current = v.with(|o| o.recording_precision());
                settings_choice(
                    false,
                    message("Final recording bit depth"),
                    available.map(|(k, n, _)| (k.into(), n.into())).to_vec(),
                    available
                        .iter()
                        .find(|(_, _, p)| *p == current)
                        .unwrap()
                        .0
                        .into(),
                    move |key| {
                        v.update(|o| {
                            o.recording_precision = available
                                .iter()
                                .find(|(k, _, _)| *k == key)
                                .map(|(_, _, p)| *p)
                        })
                    },
                )
            }),
        ))
        .child(form_row(
            "Software monitoring",
            "Hear hardware inputs through the track's effects, fader, pan, sends, delay compensation, and output routing.",
            monitoring,
        ))
        .child(dialog::actions().child(small_action("Apply", true, move || {
            if save(status, &v.get_untracked()) && studio.has_document() {
                let s = studio.clone();
                tasks.spawn(async move {
                    if let Err(e) = s.refresh_active_graph().await {
                        status.set(e);
                    }
                });
            }
        })))
}
