mod chart;
mod controls;
mod diagnostics;
mod fit;
mod linear;
mod plot;
mod rack;
mod settings;
mod task;
mod views;

use heron_dsp_runtime::protocol::PluginAnalysisSettings;
use nsh_core::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use crate::{app::action, audio::AudioSession, editor};
use plot::Plots;
use task::{Chains, Measurement, Update};

use rack::{EffectChain, Slot};

struct Panel {
    tasks: crate::tasks::WindowTasks,
    audio: Arc<AudioSession>,
    settings: Rc<settings::Settings>,
    alive: Cell<bool>,
    run: RefCell<Option<Measurement>>,
    running: Signal<bool>,
    selecting: Signal<bool>,
    chains: Signal<[EffectChain; 2]>,
    comparison: Signal<bool>,
    destination: Cell<usize>,
    choices: Signal<Option<Vec<crate::plugin_instance::Choice>>>,
    editor: Rc<editor::Editor>,
    editor_tasks: crate::tasks::WindowTasks,
    editing: Cell<bool>,
    status: Signal<String>,
    reports: Signal<Vec<Rc<Plots>>>,
    report: Signal<usize>,
    automatic: Signal<bool>,
    repeat: Signal<bool>,
    run_again: Cell<bool>,
    change_number: Cell<u64>,
}

impl Panel {
    fn start(self: &Rc<Self>) {
        if self.running.get_untracked() || self.selecting.get_untracked() {
            return;
        }
        let settings = match self.settings.read() {
            Ok(settings) => settings,
            Err(e) => {
                self.status.set(e);
                return;
            }
        };
        let [a, b] = self.chains.get_untracked();
        let enabled = |v: EffectChain| v.into_iter().filter(|slot| slot.enabled).collect();
        let chains = Chains {
            primary: enabled(a),
            comparison: self.comparison.get_untracked().then(|| enabled(b)),
        };
        match Measurement::start(self.audio.clone(), chains, settings) {
            Err(e) => self.status.set(e),
            Ok(run) => {
                self.running.set(true);
                self.status
                    .set(crate::i18n::message("Preparing measurement"));
                self.reports.set(Vec::new());
                self.run.replace(Some(run));
                let panel = self.clone();
                let revision = self.change_number.get();
                self.tasks.spawn(async move {
                    while panel.alive.get() && panel.running.get_untracked() {
                        let update =
                            panel
                                .run
                                .borrow()
                                .as_ref()
                                .and_then(|r| match r.updates.try_recv() {
                                    Ok(value) => Some(value),
                                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                        Some(Update::Failed("Analysis monitor stopped".into()))
                                    }
                                });
                        let measured = matches!(&update, Some(Update::Measured(_)));
                        match update {
                            None => {
                                timer(Duration::from_millis(60)).await;
                                continue;
                            }
                            Some(Update::Progress(phase, fraction)) => {
                                panel.status.set(format!(
                                    "{} · {:.0}%",
                                    phase,
                                    100. * fraction.clamp(0., 1.)
                                ));
                                continue;
                            }
                            Some(Update::Measured(_)) if revision != panel.change_number.get() => {
                                panel.status.set(String::new());
                            }
                            Some(Update::Measured(reports)) => {
                                let Some(plots) = reports.first() else { break };
                                panel.status.set(crate::i18n::formatted(
                                    "{samples} samples latency · {time} µs p95 block time",
                                    &[
                                        ("samples", plots.latency.to_string()),
                                        ("time", format!("{:.1}", plots.block_us)),
                                    ],
                                ));
                                panel.report.set(if reports.len() == 3 { 3 } else { 0 });
                                panel
                                    .reports
                                    .set(reports.into_iter().map(Rc::new).collect());
                            }
                            Some(Update::Cancelled) => panel
                                .status
                                .set(crate::i18n::message("Measurement cancelled")),
                            Some(Update::Failed(e)) => panel.status.set(e),
                        }
                        panel.running.set(false);
                        panel.run.take();
                        if panel.run_again.replace(false) && panel.automatic.get_untracked()
                            || measured && panel.repeat.get_untracked()
                        {
                            panel.start();
                        }
                        break;
                    }
                });
            }
        }
    }

    fn cancel(&self) {
        self.repeat.set(false);
        self.run_again.set(false);
        self.change_number.set(self.change_number.get() + 1);
        if let Some(run) = self.run.borrow().as_ref() {
            run.cancel();
            self.status
                .set(crate::i18n::message("Cancelling measurement"));
        }
    }
}

pub(crate) fn window(
    audio: Arc<AudioSession>,
    busy: Signal<bool>,
    opened: Signal<bool>,
    editor: Rc<editor::Editor>,
) -> impl IntoElement {
    let editor_tasks = crate::tasks::WindowTasks::here();
    when(
        move || opened.get(),
        move || {
            let audio = audio.clone();
            let editor = editor.clone();
            nsh_core::element::desktop::window()
                .id("plugin-analysis")
                .attributes(crate::app::window_attributes())
                .title(crate::i18n::message("Heron · Plug-in analysis"))
                .default_size(size(px(1320.), px(850.)))
                .on_open_change(move |e| opened.set(e.open))
                .content(move || {
                    measurement_window(audio.clone(), busy, editor.clone(), editor_tasks)
                })
        },
    )
}

fn measurement_window(
    audio: Arc<AudioSession>,
    busy: Signal<bool>,
    editor: Rc<editor::Editor>,
    editor_tasks: crate::tasks::WindowTasks,
) -> impl IntoElement {
    let panel = Rc::new(Panel {
        settings: settings::Settings::new(),
        tasks: crate::tasks::WindowTasks::here(),
        audio,
        alive: Cell::new(true),
        run: RefCell::default(),
        running: busy,
        selecting: signal(false),
        chains: signal([vec![], vec![]]),
        comparison: signal(false),
        destination: Cell::new(0),
        choices: signal(None),
        editor,
        editor_tasks,
        editing: Cell::new(false),
        status: signal(String::new()),
        reports: signal(Vec::new()),
        report: signal(0),
        automatic: signal(true),
        repeat: signal(false),
        run_again: Cell::new(false),
        change_number: Cell::new(0),
    });
    let owner = panel.clone();
    cleanup(move || {
        owner.alive.set(false);
        owner.run.take();
        busy.set(false);
    });
    let page = signal(0_usize);
    let fit = fit::Companion::new();
    let p = heron_native_ui::palette();
    let measure = panel.clone();
    let cancel = panel.clone();
    let compare = panel.comparison;
    let reports = panel.reports;
    let diagnostics = views::Views::new();
    let active = panel.report;
    let linear = linear::Linear::new();
    let path = linear.path;
    effect(move || {
        let mode = active.get();
        fit.parallel.set(mode == 3);
        let lane = if mode == 3 { fit.lane.get() } else { mode };
        let key = path.get();
        let curve = reports.with(|all| {
            key.and_then(|key| {
                all.get(lane).and_then(|r| {
                    r.curves
                        .iter()
                        .find(|c| (c.input, c.output) == key)
                        .cloned()
                })
            })
        });
        let same = fit.curve.with_untracked(|old| match (old, &curve) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        });
        if !same {
            fit.curve.set(curve);
        }
    });
    let status = panel.status;
    let running = panel.running;
    let automatic = panel.automatic;
    let repeat = panel.repeat;
    let expanded = panel.settings.expanded;
    let mode = panel.settings.mid_side;
    let settings = panel.settings.clone();
    let secondary = panel.clone();
    let options = panel.clone();
    let watch = panel.clone();
    let previous = RefCell::new(None);
    effect(move || {
        watch.settings.track();
        let settings = (
            watch.chains.get(),
            watch.comparison.get(),
            watch.settings.read(),
        );
        let initial = previous.borrow().is_none();
        if previous.borrow().as_ref() != Some(&settings) {
            previous.replace(Some(settings));
            watch.change_number.set(watch.change_number.get() + 1);
            watch.reports.set(Vec::new());
            if let Some(run) = watch.run.borrow().as_ref() {
                run.cancel();
            }
        }
        let revision = watch.change_number.get();
        if automatic.get() && !initial {
            let next = watch.clone();
            watch.tasks.spawn(async move {
                timer(Duration::from_millis(350)).await;
                if next.change_number.get() != revision || !next.alive.get() {
                    return;
                }
                if next.running.get_untracked() {
                    next.run_again.set(true);
                } else {
                    next.start();
                }
            });
        }
    });
    let legend = panel.settings.clone();
    let last_results = reports;
    let bar = view()
        .min_h(px(48.))
        .content_center()
        .flex_shrink_0()
        .px(px(16.))
        .gap(px(16.))
        .items_center()
        .flex_row()
        .flex_wrap()
        .bg(rgb(p.surface))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(dynamic(move || {
            let start = measure.clone();
            let stop = cancel.clone();
            if running.get() {
                controls::pill("Cancel", true, false, move || stop.cancel()).into_element()
            } else {
                controls::pill("Analyze", true, false, move || start.start()).into_element()
            }
        }))
        .child(controls::check("Auto analyze", automatic))
        .child(controls::check("Repeat analysis", repeat))
        .child(
            view()
                .flex_1()
                .min_w(px(110.))
                .gap(px(8.))
                .items_center()
                .flex_row()
                .child(view().w(px(8.)).h(px(8.)).rounded_full().bg(move || {
                    rgb(if running.get() {
                        p.action
                    } else if last_results.with(|v| !v.is_empty()) {
                        p.meter
                    } else {
                        p.muted
                    })
                }))
                .child(
                    text(move || {
                        let detail = status.get();
                        if reports.with(|v| !v.is_empty()) {
                            crate::i18n::message("Up to date")
                        } else if detail.is_empty() {
                            crate::i18n::message("No results")
                        } else {
                            detail
                        }
                    })
                    .text_size(px(10.))
                    .truncate(),
                )
                .child(
                    text(move || {
                        legend.track();
                        legend
                            .read()
                            .map(|s| {
                                format!(
                                    "{} kHz · {} samples",
                                    f64::from(s.sample_rate) / 1000.,
                                    s.block_size
                                )
                            })
                            .unwrap_or_default()
                    })
                    .text_size(px(10.))
                    .font_family("Cascadia Mono")
                    .text_color(rgb(p.muted)),
                ),
        )
        .child(settings.level_control())
        .child(controls::segment(
            &["L/R", "M/S"],
            move || usize::from(mode.get()),
            move |i| mode.set(i == 1),
        ))
        .child(
            nsh_base::button()
                .w(px(28.))
                .h(px(28.))
                .justify_center()
                .items_center()
                .accessibility_label(crate::i18n::message("Measurement settings"))
                .on_press(move || expanded.update(|v| *v = !*v))
                .child(heron_native_ui::icons::glyph(
                    heron_native_ui::icons::Icon::Settings2,
                    16.,
                    p.muted,
                )),
        );
    let rack_lane = signal(0usize);
    let rack = view()
        .w(px(240.))
        .flex_shrink_0()
        .bg(rgb(p.surface))
        .border_r_1()
        .border_color(rgb(p.border))
        .child(
            scroll().flex_1().child(
                view()
                    .p(px(12.))
                    .gap(px(12.))
                    .child(controls::check("Compare chains", compare))
                    .child(when(
                        move || compare.get(),
                        move || {
                            controls::segment(
                                &["Chain A", "Chain B"],
                                move || rack_lane.get(),
                                move |i| rack_lane.set(i),
                            )
                        },
                    ))
                    .child(dynamic(move || {
                        rack::chain(
                            secondary.clone(),
                            if compare.get() { rack_lane.get() } else { 0 },
                        )
                    }))
                    .child(rack::picker(options)),
            ),
        );
    let results = dynamic(move || {
        let selection = active.get();
        let parallel = selection == 3;
        let plots = reports.with(|all| all.get(if parallel { 0 } else { selection }).cloned())?;
        let overlay = reports.with(|all| parallel.then(|| all.get(1).cloned()).flatten());
        let page = page.get();
        Some(if page == 0 {
            linear
                .view(plots, overlay, fit, selection != 2)
                .into_element()
        } else {
            diagnostics.view(page, plots, overlay).into_element()
        })
    });
    let empty_settings = panel.settings.clone();
    let empty = when(
        move || reports.with(|v| v.is_empty()),
        move || {
            let s = empty_settings.clone();
            dynamic(move || {
                s.track();
                diagnostics::empty(page.get(), running.get(), &s.read().unwrap_or_default())
            })
        },
    );
    let body = view()
        .flex_row()
        .flex_1()
        .overflow_hidden()
        .child(rack)
        .child(
            view()
                .flex_1()
                .overflow_hidden()
                .child(diagnostics::tabs(page, compare, active))
                .child(empty)
                .child(results),
        )
        .child(when(
            move || expanded.get(),
            move || {
                view()
                    .w(px(320.))
                    .bg(rgb(p.surface))
                    .border_l_1()
                    .border_color(rgb(p.border))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .h(px(38.))
                            .px(px(10.))
                            .child(crate::i18n::caption("Measurement settings").flex_1())
                            .child(action("Close", move || expanded.set(false))),
                    )
                    .child(scroll().flex_1().child(settings.view()))
            },
        ));
    view()
        .w_full()
        .h_full()
        .bg(rgb(p.canvas))
        .text_color(rgb(p.text))
        .font_family("Inter")
        .child(crate::app::auxiliary_titlebar("Plugin Analysis"))
        .child(bar)
        .child(body)
        .child(fit.view())
}
fn path_name(mid_side: bool, input: u32, output: u32) -> String {
    let channel = |n: u32| match (mid_side, n) {
        (false, 0) => "L".into(),
        (false, 1) => "R".into(),
        (true, 0) => "M".into(),
        (true, 1) => "S".into(),
        (_, n) => (n + 1).to_string(),
    };
    format!("{} → {}", channel(input), channel(output))
}
