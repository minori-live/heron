mod diagnostics;
mod fit;
mod plot;
mod settings;
mod task;

use heron_dsp_runtime::protocol::{PluginAnalysisSettings, PluginLocator};
use nsh_core::prelude::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use crate::{app::action, audio::AudioSession, editor};
use plot::Plots;
use task::{Chains, Measurement, Update};

type EffectChain = Vec<(String, PluginLocator)>;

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
    choices: Signal<Option<(PathBuf, Vec<editor::Class>)>>,
    status: Signal<String>,
    plots: Signal<Option<Rc<Plots>>>,
    map: Signal<usize>,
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
        let locators = |v: EffectChain| v.into_iter().map(|(_, p)| p).collect();
        let chains = Chains {
            primary: locators(a),
            comparison: self.comparison.get_untracked().then(|| locators(b)),
        };
        match Measurement::start(self.audio.clone(), chains, settings) {
            Err(e) => self.status.set(e),
            Ok(run) => {
                self.running.set(true);
                self.status
                    .set(crate::i18n::message("Preparing measurement"));
                self.plots.set(None);
                self.run.replace(Some(run));
                let panel = self.clone();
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
                            Some(Update::Measured(plots)) => {
                                panel.status.set(crate::i18n::formatted(
                                    "{samples} samples latency · {time} µs p95 block time",
                                    &[
                                        ("samples", plots.latency.to_string()),
                                        ("time", format!("{:.1}", plots.block_us)),
                                    ],
                                ));
                                panel.map.set(0);
                                panel.plots.set(Some(Rc::new(plots)));
                            }
                            Some(Update::Cancelled) => panel
                                .status
                                .set(crate::i18n::message("Measurement cancelled")),
                            Some(Update::Failed(e)) => panel.status.set(e),
                        }
                        panel.running.set(false);
                        panel.run.take();
                    }
                });
            }
        }
    }

    fn cancel(&self) {
        if let Some(run) = self.run.borrow().as_ref() {
            run.cancel();
            self.status
                .set(crate::i18n::message("Cancelling measurement"));
        }
    }

    fn choose(self: &Rc<Self>, lane: usize) {
        if self.running.get_untracked() || self.selecting.get_untracked() {
            return;
        }
        self.destination.set(lane);
        self.choices.set(None);
        self.selecting.set(true);
        let panel = self.clone();
        spawn(async move {
            let result = async {
                let Some((path, classes)) = crate::plugin_instance::pick().await? else {
                    return Ok(None);
                };
                let effects: Vec<_> = classes
                    .into_iter()
                    .filter(|c| {
                        !c.categories
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case("instrument"))
                    })
                    .collect();
                if effects.is_empty() {
                    return Err(crate::i18n::message("Choose an audio effect to measure"));
                }
                Ok(Some((path, effects)))
            }
            .await;
            if !panel.alive.get() {
                return;
            }
            match result {
                Ok(selection) => panel.choices.set(selection),
                Err(e) => panel.status.set(e),
            }
            panel.selecting.set(false);
        });
    }
}

pub fn panel(audio: Arc<AudioSession>, busy: Signal<bool>) -> impl IntoElement {
    let opened = signal(false);
    view()
        .child(action("Spectrum analysis", move || opened.set(true)))
        .child(when(
            move || opened.get(),
            move || {
                let audio = Arc::clone(&audio);
                nsh_core::element::desktop::window()
                    .id("plugin-analysis")
                    .title(crate::i18n::message("Heron · Plug-in analysis"))
                    .default_size(size(px(720.), px(680.)))
                    .on_open_change(move |e| opened.set(e.open))
                    .content(move || measurement_window(Arc::clone(&audio), busy))
            },
        ))
}

fn measurement_window(audio: Arc<AudioSession>, busy: Signal<bool>) -> impl IntoElement {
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
        status: signal(String::new()),
        plots: signal(None),
        map: signal(0),
    });
    let owner = panel.clone();
    cleanup(move || {
        owner.alive.set(false);
        owner.run.take();
        busy.set(false);
    });
    let measure = panel.clone();
    let cancel = panel.clone();
    let options = panel.clone();
    let status = panel.status;
    let running = panel.running;
    let plots = panel.plots;
    let map = panel.map;
    let compare = panel.comparison;
    let secondary = panel.clone();
    scroll().flex_1().child(
        view()
            .gap_2()
            .p(px(20.))
            .bg(rgb(0x19222c))
            .text_color(rgb(0xebeff3))
            .child(chain_row(panel.clone(), 0))
            .child(panel.settings.view())
            .child(when(
                move || compare.get(),
                move || chain_row(secondary.clone(), 1),
            ))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(dynamic(move || {
                        action(
                            if compare.get() {
                                "Measure A only"
                            } else {
                                "Difference A − B"
                            },
                            move || {
                                if !running.get_untracked() {
                                    compare.set(!compare.get_untracked());
                                    plots.set(None);
                                }
                            },
                        )
                    }))
                    .child(dynamic(move || {
                        let start = measure.clone();
                        let stop = cancel.clone();
                        if running.get() {
                            action("Cancel measurement", move || stop.cancel()).into_element()
                        } else {
                            action("Measure", move || start.start()).into_element()
                        }
                    })),
            )
            .child(dynamic(move || {
                options.choices.get().map(|(path, classes)| {
                    let mut row = view().flex_row().gap_2();
                    for class in classes {
                        let panel = options.clone();
                        let path = path.clone();
                        let name = class.name.clone();
                        row = row.child(action(class.name, move || {
                            if panel.running.get_untracked() {
                                return;
                            }
                            match editor::format(&path) {
                                Ok(format) => {
                                    let lane = panel.destination.get();
                                    if panel.chains.get_untracked()[lane].len() >= 16 {
                                        panel.status.set(crate::i18n::message(
                                            "Each chain supports up to 16 effects",
                                        ));
                                        return;
                                    }
                                    panel.chains.update(|c| {
                                        c[lane].push((
                                            name.clone(),
                                            PluginLocator {
                                                format,
                                                artifact_path: path.to_string_lossy().into_owned(),
                                                native_id: class.class_id.clone(),
                                            },
                                        ))
                                    });
                                    panel.plots.set(None);
                                    panel.choices.set(None);
                                }
                                Err(e) => panel.status.set(e),
                            }
                        }));
                    }
                    row
                })
            }))
            .child(text(move || status.get()))
            .child(dynamic(move || {
                plots.get().map(|p| fit::launcher(p.curves.clone()))
            }))
            .child(dynamic(move || {
                plots.get().map(|plots| {
                    let index = map.get().min(plots.maps.len() - 1);
                    let selected = &plots.maps[index];
                    let mut tabs = view().flex_row().gap_2();
                    for (i, m) in plots.maps.iter().enumerate() {
                        let sweep = if m.logarithmic { "Log" } else { "Linear" };
                        let channel = match (plots.report.settings.mid_side, m.channel) {
                            (true, 0) => "Mid",
                            (true, _) => "Side",
                            (false, 0) => "Left",
                            (false, _) => "Right",
                        };
                        tabs = tabs.child(action(
                            format!(
                                "{}{} · {}",
                                if i == index { "✓ " } else { "" },
                                crate::i18n::message(channel),
                                crate::i18n::message(sweep)
                            ),
                            move || map.set(i),
                        ));
                    }
                    view()
                        .gap_2()
                        .child(tabs)
                        .child(selected.view())
                        .child(diagnostics::panel(Rc::clone(&plots), selected.channel))
                })
            })),
    )
}

fn chain_row(panel: Rc<Panel>, lane: usize) -> impl IntoElement {
    let chain = panel.chains;
    let add = panel.clone();
    let heading = if lane == 0 { "A" } else { "B" };
    view()
        .gap_1()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text(move || {
                    let template = if chain.get()[lane].is_empty() {
                        "Chain {chain} · Through connection"
                    } else {
                        "Chain {chain}"
                    };
                    crate::i18n::message(template).replace("{chain}", heading)
                }))
                .child(action(
                    crate::i18n::message("Add effect to {chain}").replace("{chain}", heading),
                    move || add.choose(lane),
                )),
        )
        .child(dynamic(move || {
            let chains = chain.get();
            let mut v = view().gap_1();
            for (i, (name, _)) in chains[lane].iter().enumerate() {
                let up = panel.clone();
                let remove = panel.clone();
                let mut row = view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(text(format!("{}   {name}", i + 1)));
                if i > 0 {
                    row = row.child(action("Move up", move || {
                        if !up.running.get_untracked() {
                            up.chains.update(|c| c[lane].swap(i, i - 1));
                            up.plots.set(None);
                        }
                    }));
                }
                v = v.child(row.child(action("Remove", move || {
                    if !remove.running.get_untracked() {
                        remove.chains.update(|c| {
                            c[lane].remove(i);
                        });
                        remove.plots.set(None);
                    }
                })));
            }
            v
        }))
}
