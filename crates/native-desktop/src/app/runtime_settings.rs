use super::{action, dialog, settings::section};
use crate::{audio::AudioSession, i18n::message, preferences::options::Options};
use heron_native_ui::choice;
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
    view()
        .gap_1()
        .child(text(move || message(label)).text_size(px(12.)))
        .child(choice(
            message(label),
            options,
            selected.map_or_else(|| "auto".into(), |n| n.to_string()),
            move |s| apply(s.parse().ok()),
        ))
}
pub(super) fn engine(audio: Arc<AudioSession>, status: Signal<String>) -> impl IntoElement {
    let value = signal(Options::read().unwrap_or_default());
    let resolved = audio.host.resolved_config();
    let controls = dynamic(move || {
        let v = value.get();
        let a = v.workers;
        let b = v.blocking_threads;
        view()
            .gap(px(12.))
            .child(numbers("Worker threads", 1..=8, a, move |a| {
                value.update(|v| v.workers = a)
            }))
            .child(numbers("Blocking threads", 2..=16, b, move |b| {
                value.update(|v| v.blocking_threads = b)
            }))
    });
    section(
        "Audio engine",
        view()
            .gap(px(12.))
            .child(
                text(format!(
                    "{} / {} · {}",
                    resolved.worker_threads,
                    resolved.max_blocking_threads,
                    message("Active threads")
                ))
                .text_size(px(12.)),
            )
            .child(controls)
            .child(
                dialog::actions().child(dialog::primary("Apply on next launch", move || {
                    save(status, &value.get_untracked());
                })),
            ),
    )
}
pub(super) fn recording(
    studio: std::rc::Rc<crate::studio::Session>,
    status: Signal<String>,
) -> impl IntoElement {
    let v = signal(Options::read().unwrap_or_default());
    let tasks = studio.tasks;
    let swap = action("Browse…", move || {
        tasks.spawn(async move {
            match pick_paths(OpenDialog::folders().title(message("Recording swap directory"))).await
            {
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
        choice(
            message("Low latency plug-in budget"),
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
    view()
        .gap(px(15.))
        .child(section(
            "Recording swap directory",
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
                    .text_size(px(13.)),
                )
                .child(swap),
        ))
        .child(section(
            "Recording bit depth",
            dynamic(move || {
                use heron_project_document::takes::RecordingPrecision::{Float32, Pcm16, Pcm24};
                let available = [
                    ("float32", "32-bit float", Float32),
                    ("pcm24", "24-bit PCM", Pcm24),
                    ("pcm16", "16-bit PCM", Pcm16),
                ];
                let current = v.with(|o| o.recording_precision());
                choice(
                    message("Recording bit depth"),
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
        .child(section("Low latency plug-in budget", budget))
        .child(section("Monitoring", monitoring))
        .child(dialog::actions().child(dialog::primary("Apply", move || {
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
