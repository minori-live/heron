use super::{Curve, Fit};
use crate::{analysis::plot::trace, app::action};
use nsh_core::{
    element::desktop,
    file_dialog::{FileFilter, SaveDialog},
    prelude::*,
};
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub fn launcher(curves: Vec<Arc<Curve>>) -> impl IntoElement {
    let opened = signal(false);
    view()
        .child(action("EQ Fit", move || opened.set(true)))
        .child(when(
            move || opened.get(),
            move || {
                let curves = curves.clone();
                desktop::window()
                    .id("analysis-eq-fit")
                    .parent("plugin-analysis")
                    .title(crate::i18n::message("Heron · EQ Fit"))
                    .default_size(size(px(660.), px(620.)))
                    .on_open_change(move |e| opened.set(e.open))
                    .content(move || body(curves.clone()))
            },
        ))
}

struct Job {
    tasks: crate::tasks::WindowTasks,
    alive: Rc<AtomicBool>,
    cancel: RefCell<Option<Arc<AtomicBool>>>,
    busy: Signal<bool>,
    result: Signal<Option<Rc<Fit>>>,
    status: Signal<String>,
}

impl Job {
    fn cancel(&self) {
        if let Some(flag) = self.cancel.borrow().as_ref() {
            flag.store(true, Ordering::Release);
        }
    }

    fn start(self: &Rc<Self>, curve: Arc<Curve>, quota: usize) {
        if self.busy.get_untracked() {
            return;
        }
        let flag = Arc::new(AtomicBool::new(false));
        self.cancel.replace(Some(Arc::clone(&flag)));
        self.busy.set(true);
        self.status
            .set(crate::i18n::message("Fitting measured response…"));
        self.result.set(None);
        let job = Rc::clone(self);
        self.tasks.spawn(async move {
            let cancelled = Arc::clone(&flag);
            let fit = blocking(move || curve.fit(quota, &flag)).await;
            if !job.alive.load(Ordering::Acquire) {
                return;
            }
            job.cancel.take();
            job.busy.set(false);
            if cancelled.load(Ordering::Acquire) {
                job.status.set(crate::i18n::message("Fit cancelled"));
                return;
            }
            match fit {
                Ok(Ok(fit)) => {
                    job.result.set(Some(Rc::new(fit)));
                    job.status.set(String::new());
                }
                Ok(Err(e)) => job.status.set(e),
                Err(e) => job.status.set(e.to_string()),
            }
        });
    }
}

fn body(curves: Vec<Arc<Curve>>) -> impl IntoElement {
    let selected = signal(curves.iter().position(|r| r.input == r.output).unwrap_or(0));
    let quota = signal(3_usize);
    let job = Rc::new(Job {
        tasks: crate::tasks::WindowTasks::here(),
        alive: Rc::new(AtomicBool::new(true)),
        cancel: RefCell::default(),
        busy: signal(false),
        result: signal(None),
        status: signal(String::new()),
    });
    let owner = Rc::clone(&job);
    cleanup(move || {
        owner.alive.store(false, Ordering::Release);
        owner.cancel();
    });
    let mut sources = view().flex_row().gap_2();
    for (i, curve) in curves.iter().enumerate() {
        let j = Rc::clone(&job);
        let label = format!("{} → {}", curve.input + 1, curve.output + 1);
        sources = sources.child(dynamic(move || {
            let j = Rc::clone(&j);
            action(
                format!("{}{}", if selected.get() == i { "✓ " } else { "" }, label),
                move || {
                    if !j.busy.get_untracked() && i != selected.get_untracked() {
                        selected.set(i);
                        j.result.set(None);
                        j.status.set(String::new());
                    }
                },
            )
        }));
    }
    let run = Rc::clone(&job);
    let adjust = Rc::clone(&job);
    let more = Rc::clone(&job);
    let inputs = curves.clone();
    let status = job.status;
    let result = job.result;
    let lifetime = Rc::clone(&job.alive);
    scroll().flex_1().child(
        view()
            .p(px(20.))
            .gap_2()
            .bg(rgb(0x19222c))
            .text_color(rgb(0xebeff3))
            .child(crate::i18n::caption("Measured input → output"))
            .child(sources)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(action("−", move || {
                        if !adjust.busy.get_untracked() {
                            quota.set(quota.get_untracked().saturating_sub(1).max(1));
                            adjust.result.set(None);
                        }
                    }))
                    .child(text(move || {
                        crate::i18n::formatted(
                            "Up to {count} bands",
                            &[("count", quota.get().to_string())],
                        )
                    }))
                    .child(action("+", move || {
                        if !more.busy.get_untracked() {
                            quota.set((quota.get_untracked() + 1).min(24));
                            more.result.set(None);
                        }
                    }))
                    .child(dynamic(move || {
                        let j = Rc::clone(&run);
                        if j.busy.get() {
                            action("Cancel fit", move || j.cancel()).into_element()
                        } else {
                            let curve = inputs.get(selected.get()).cloned();
                            action("Fit EQ", move || {
                                if let Some(c) = &curve {
                                    j.start(Arc::clone(c), quota.get_untracked());
                                }
                            })
                            .into_element()
                        }
                    })),
            )
            .child(text(move || status.get()))
            .child(dynamic(move || {
                let curve = curves.get(selected.get())?;
                let fit = result.get()?;
                let mut details = view()
                    .gap_2()
                    .child(text(crate::i18n::formatted(
                        "{bands} bands · output {gain} dB · RMS error {rms} dB · peak {peak} dB",
                        &[
                            ("bands", fit.bands.len().to_string()),
                            ("gain", format!("{:+.2}", fit.gain)),
                            ("rms", format!("{:.3}", fit.rms)),
                            ("peak", format!("{:.3}", fit.max)),
                        ],
                    )))
                    .child(crate::i18n::caption(
                        "Measured (teal) · fitted (gold) · residual (violet) · ±24 dB",
                    ))
                    .child(trace(
                        &curve.hz,
                        &[
                            (&curve.db, 0x85dccc),
                            (&fit.fitted, 0xffcd72),
                            (&fit.residual, 0xc09ce8),
                        ],
                    ));
                for (i, b) in fit.bands.iter().enumerate() {
                    details = details.child(text(format!(
                        "{}   {:?}   {:.1} Hz   {:+.2} dB   Q {:.2}",
                        i + 1,
                        b.shape,
                        b.hz,
                        b.db,
                        b.q
                    )));
                }
                for &warning in &fit.warnings {
                    details = details.child(crate::i18n::caption(warning));
                }
                let alive = Rc::clone(&lifetime);
                Some(details.child(action("Export Heron EQ preset", move || {
                    let preset = fit.preset();
                    let alive = Rc::clone(&alive);
                    spawn(async move {
                        let saved = async {
                            let Some(path) = pick_save_path(
                                SaveDialog::new()
                                    .title(crate::i18n::message("Export Heron EQ preset"))
                                    .file_name("Measured EQ.json")
                                    .filter(FileFilter::new("Heron EQ preset", ["json"])),
                            )
                            .await?
                            else {
                                return Ok::<_, String>(None);
                            };
                            blocking(move || write_preset(&path, &preset))
                                .await
                                .map_err(|e| e.to_string())??;
                            Ok(Some("Preset exported".into()))
                        }
                        .await;
                        if alive.load(Ordering::Acquire) {
                            match saved {
                                Ok(Some(s)) | Err(s) => status.set(s),
                                Ok(None) => {}
                            }
                        }
                    });
                })))
            })),
    )
}

fn write_preset(path: &Path, preset: &serde_json::Value) -> Result<(), String> {
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temporary, preset).map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
