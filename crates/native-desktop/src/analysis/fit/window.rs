use super::{Curve, Fit};
use crate::{
    analysis::{
        chart::{Axes, Series, chart, extent},
        controls::pill,
    },
    app::action,
};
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

#[derive(Clone, Copy)]
pub struct Companion {
    opened: Signal<bool>,
    window: Signal<Option<desktop::WindowRef>>,
    pub lane: Signal<usize>,
    pub curve: Signal<Option<Arc<Curve>>>,
    pub parallel: Signal<bool>,
}
impl Companion {
    pub fn new() -> Self {
        Self {
            opened: signal(false),
            window: signal(None),
            lane: signal(0),
            curve: signal(None),
            parallel: signal(false),
        }
    }
    pub fn open(self, lane: usize) {
        self.lane.set(lane);
        if let Some(win) = self.window.get_untracked() {
            win.show();
            win.focus();
        } else {
            self.opened.set(true);
        }
    }
    pub fn view(self) -> impl IntoElement {
        when(
            move || self.opened.get(),
            move || {
                desktop::window()
                    .id("analysis-eq-fit")
                    .parent("plugin-analysis")
                    .attributes(crate::app::window_attributes())
                    .title(crate::i18n::message("Heron · EQ Fit"))
                    .default_size(size(px(900.), px(740.)))
                    .on_open_change(move |e| {
                        if !e.open {
                            self.window.set(None);
                            self.opened.set(false);
                        }
                    })
                    .content(move || {
                        self.window.set(Some(desktop::current_window()));
                        body(self)
                    })
            },
        )
    }
}

struct Job {
    tasks: crate::tasks::WindowTasks,
    alive: Rc<AtomicBool>,
    cancel: RefCell<Option<Arc<AtomicBool>>>,
    busy: Signal<bool>,
    result: Signal<Option<Rc<Fit>>>,
    status: Signal<String>,
    elapsed: Signal<u128>,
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
            let started = std::time::Instant::now();
            let fit = blocking(move || curve.fit(quota, &flag)).await;
            let elapsed = started.elapsed().as_millis();
            if !job.alive.load(Ordering::Acquire)
                || !job
                    .cancel
                    .borrow()
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &cancelled))
            {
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
                    job.elapsed.set(elapsed);
                    job.result.set(Some(Rc::new(fit)));
                    job.status.set(String::new());
                }
                Ok(Err(e)) => job.status.set(e),
                Err(e) => job.status.set(e.to_string()),
            }
        });
    }
}

fn body(companion: Companion) -> impl IntoElement {
    let curve = companion.curve;
    let height = signal(680f32);
    let quota = signal("3".to_string());
    let job = Rc::new(Job {
        tasks: crate::tasks::WindowTasks::here(),
        alive: Rc::new(AtomicBool::new(true)),
        cancel: RefCell::default(),
        busy: signal(false),
        result: signal(None),
        status: signal(String::new()),
        elapsed: signal(0),
    });
    let owner = Rc::clone(&job);
    cleanup(move || {
        owner.alive.store(false, Ordering::Release);
        owner.cancel();
    });
    let invalidation = job.clone();
    effect(move || {
        curve.with(|_| ());
        invalidation.cancel();
        invalidation.cancel.take();
        invalidation.busy.set(false);
        invalidation.result.set(None);
        invalidation.status.set(String::new());
    });
    let run = Rc::clone(&job);
    let quota_job = Rc::clone(&job);
    let elapsed = job.elapsed;
    let status = job.status;
    let result = job.result;
    let lifetime = Rc::clone(&job.alive);
    let p = heron_native_ui::palette();
    let toolbar = view()
        .h(px(48.))
        .px(px(16.))
        .gap(px(12.))
        .flex_row()
        .items_center()
        .bg(rgb(p.surface))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(when(
            move || companion.parallel.get(),
            move || {
                dynamic(move || {
                    view().w(px(160.)).child(heron_native_ui::choice(
                        crate::i18n::message("Chain"),
                        vec![
                            ("0".into(), crate::i18n::message("Chain A")),
                            ("1".into(), crate::i18n::message("Chain B")),
                        ],
                        companion.lane.get().to_string(),
                        move |s| {
                            if let Ok(lane) = s.parse() {
                                companion.lane.set(lane)
                            }
                        },
                    ))
                })
            },
        ))
        .child(
            text(crate::i18n::message("EQ quota"))
                .text_size(px(10.))
                .text_color(rgb(p.muted)),
        )
        .child(
            nsh_core::element::input()
                .h(px(32.))
                .w(px(70.))
                .px(px(8.))
                .rounded(px(10.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.border))
                .placeholder(crate::i18n::message("EQ quota"))
                .value(quota)
                .on_change(move |v: &str| {
                    quota.set(v.into());
                    quota_job.result.set(None);
                }),
        )
        .child(dynamic(move || {
            let j = run.clone();
            if j.busy.get() {
                return pill("Cancel", false, false, move || j.cancel()).into_element();
            }
            let bands = quota
                .get()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=24).contains(n));
            let measurement = curve.get();
            pill(
                if result.get().is_some() {
                    "Fit again"
                } else {
                    "Fit EQ"
                },
                true,
                measurement.is_none() || bands.is_none(),
                move || {
                    if let (Some(c), Some(n)) = (&measurement, bands) {
                        j.start(Arc::clone(c), n);
                    }
                },
            )
            .into_element()
        }));
    let response = dynamic(move || {
        let c = curve.get()?;
        let fit = result.get();
        let name = crate::analysis::path_name(c.mid_side, c.input, c.output);
        let line = |caption: String, values: &[f64], ink, dashed| Series {
            name: caption,
            points: Rc::new(c.hz.iter().copied().zip(values.iter().copied()).collect()),
            ink,
            dashed,
        };
        let mut lines = vec![line(name.clone(), &c.db, p.input, false)];
        if let Some(f) = fit {
            lines.push(line(
                format!("{} · {name}", crate::i18n::message("Fitted EQ")),
                &f.fitted,
                p.action,
                true,
            ));
        }
        Some(chart(
            Axes {
                title: "Frequency response",
                x: "Hz",
                y: "dB",
                horizontal: (c.hz[0], c.hz[c.hz.len() - 1]),
                vertical: extent(&lines, 6.),
                logarithmic: true,
            },
            lines,
            None,
        ))
    });
    let details = dynamic(move || {
        let fit = result.get()?;
        let c = curve.get()?;
        let avg = c.db.iter().sum::<f64>() / c.db.len() as f64;
        let gain_only =
            (c.db.iter().map(|x| (x - avg).powi(2)).sum::<f64>() / c.db.len() as f64).sqrt();
        let mut metrics = view()
            .h(px(68.))
            .flex_row()
            .bg(rgb(p.surface))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(p.border));
        for (label, value, unit) in [
            ("Overall Gain", fit.gain, "dB"),
            ("RMS error", fit.rms, "dB"),
            ("Maximum error", fit.max, "dB"),
            ("Gain-only RMS", gain_only, "dB"),
            ("Fit time", elapsed.get() as f64, "ms"),
        ] {
            metrics = metrics.child(
                view()
                    .flex_1()
                    .gap(px(8.))
                    .justify_center()
                    .px(px(16.))
                    .border_r_1()
                    .border_color(rgb(p.border))
                    .child(
                        text(crate::i18n::message(label))
                            .text_size(px(10.))
                            .text_color(rgb(p.muted)),
                    )
                    .child(
                        text(format!("{:.2} {unit}", (value * 100.).round() / 100.))
                            .font_family("Cascadia Mono")
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD),
                    ),
            );
        }
        let residual = Series {
            name: crate::i18n::message("Residual (measured − fitted)"),
            points: Rc::new(
                c.hz.iter()
                    .copied()
                    .zip(fit.residual.iter().copied())
                    .collect(),
            ),
            ink: p.action,
            dashed: false,
        };
        let axes = Axes {
            title: "Residual (measured − fitted)",
            x: "Hz",
            y: "dB",
            horizontal: (c.hz[0], c.hz[c.hz.len() - 1]),
            vertical: extent(std::slice::from_ref(&residual), 3.),
            logarithmic: true,
        };
        let residual = chart(axes, vec![residual], None);
        let mut details = view()
            .p(px(16.))
            .w(px(330.))
            .gap(px(10.))
            .bg(rgb(p.surface))
            .child(
                text(crate::i18n::formatted(
                    "{used} of {quota} EQ sections used. Overall Gain is outside the quota.",
                    &[
                        ("used", fit.bands.len().to_string()),
                        ("quota", quota.get()),
                    ],
                ))
                .text_size(px(10.))
                .text_color(rgb(p.muted)),
            );
        if fit.bands.is_empty() {
            details = details.child(
                text(crate::i18n::message(
                    "Overall Gain is sufficient; no EQ sections are needed.",
                ))
                .text_size(px(10.))
                .text_color(rgb(p.muted)),
            );
        }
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
        let expanded = signal(false);
        let preset = fit.clone();
        details = details
            .child(action("Heron EQ preset", move || {
                expanded.update(|v| *v = !*v)
            }))
            .child(when(
                move || expanded.get(),
                move || {
                    let data = serde_json::to_string_pretty(&preset.preset())
                        .expect("EQ preset is a JSON value");
                    let copy = data.clone();
                    view()
                        .gap_1()
                        .child(action("Copy preset", move || {
                            let _response = set_clipboard(copy.clone());
                        }))
                        .child(text(data).text_xs())
                },
            ));
        let alive = Rc::clone(&lifetime);
        let details = details.child(action("Export Heron EQ preset", move || {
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
        }));
        Some(
            view().child(metrics).child(
                view()
                    .min_h(px(290.))
                    .flex_row()
                    .child(details)
                    .child(residual),
            ),
        )
    });
    view()
        .w_full()
        .h_full()
        .on_layout(move |b: &Bounds<Points>| {
            if height.get_untracked() != b.size.height.0 {
                height.set(b.size.height.0);
            }
        })
        .font_family("Inter")
        .bg(rgb(p.canvas))
        .text_color(rgb(p.text))
        .child(crate::app::auxiliary_titlebar("Parametric EQ fit"))
        .child(toolbar)
        .child(when(
            move || !status.get().is_empty(),
            move || {
                view()
                    .p(px(8.))
                    .child(text(move || status.get()).text_size(px(11.)))
            },
        ))
        .child(when(
            move || curve.get().is_none(),
            move || {
                view()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(crate::i18n::caption(
                        "Select a measured input → output path in Plugin Analysis.",
                    ))
            },
        ))
        .child(
            view()
                .style_with(move |v| {
                    if result.get().is_some() {
                        v.h(px((height.get() * 0.48).clamp(280., 560.)))
                    } else {
                        v.flex_1()
                    }
                })
                .child(response),
        )
        .child(
            scroll()
                .style_with(move |v| {
                    if result.get().is_some() {
                        v.flex_1()
                    } else {
                        v.hidden()
                    }
                })
                .child(details),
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
