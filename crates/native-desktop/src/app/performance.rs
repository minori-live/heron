use crate::i18n::message;
use heron_dsp_runtime::protocol::AudioRuntime;
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_core::prelude::*;
use std::path::PathBuf;
use sysinfo::{Disks, System};

#[derive(Clone, Default, PartialEq)]
struct Sample {
    cpu: Option<f32>,
    cores: Vec<f32>,
    used: u64,
    total: u64,
    storage: Vec<(String, u64, u64)>,
}
#[derive(Clone, Copy)]
pub(super) struct Monitor {
    sample: Signal<Sample>,
    refresh: Signal<bool>,
}

impl Monitor {
    pub fn start(document: impl Fn() -> Option<PathBuf> + 'static) -> Self {
        let monitor = Self {
            sample: signal(Sample::default()),
            refresh: signal(false),
        };
        spawn(async move {
            let Ok(mut system) = System::new() else {
                return;
            };
            let Ok(mut disks) = Disks::new() else { return };
            let mut first = true;
            let mut polls = 0u8;
            loop {
                let project = document();
                let storage = polls == 0 || monitor.refresh.get_untracked();
                monitor.refresh.set(false);
                let sample = blocking(move || {
                    let swap = crate::preferences::options::Options::read()
                        .ok()
                        .and_then(|o| o.swap)
                        .unwrap_or_else(std::env::temp_dir);
                    system.refresh_cpu_usage();
                    system.refresh_memory();
                    if storage {
                        disks.refresh(true);
                    }
                    let volumes = [
                        ("Project", project),
                        ("Recording swap directory", Some(swap)),
                    ]
                    .into_iter()
                    .filter_map(|(name, path)| {
                        let path = path?;
                        let disk = disks
                            .iter()
                            .filter(|d| path.starts_with(d.mount_point()))
                            .max_by_key(|d| d.mount_point().components().count())?;
                        Some((name.to_owned(), disk.available_space(), disk.total_space()))
                    })
                    .collect();
                    let snapshot = Sample {
                        cpu: (!first).then(|| system.global_cpu_usage()),
                        cores: system.cpus().iter().map(|c| c.usage()).collect(),
                        used: system.used_memory(),
                        total: system.total_memory(),
                        storage: volumes,
                    };
                    (system, disks, snapshot)
                })
                .await;
                let Ok((s, d, value)) = sample else {
                    break;
                };
                system = s;
                disks = d;
                first = false;
                polls = (polls + 1) % 8;
                monitor.sample.set(value);
                for _ in 0..8 {
                    timer(std::time::Duration::from_millis(250)).await;
                    if monitor.refresh.get_untracked() {
                        break;
                    }
                }
            }
        });
        monitor
    }
    pub fn widget(self, runtime: Signal<Option<AudioRuntime>>) -> impl IntoElement {
        let value = self.sample;
        let display = move || {
            value.with(|s| {
                let cpu = s.cpu.map_or_else(|| "—".into(), |v| format!("{v:.0}%"));
                let mem = if s.total > 0 {
                    format!("{:.0}%", 100. * s.used as f64 / s.total as f64)
                } else {
                    "—".into()
                };
                format!("CPU {cpu}    MEM {mem}")
            })
        };
        nsh_base::popover()
            .trigger(
                nsh_base::button()
                    .accessibility_label(message("Performance monitor"))
                    .px(px(8.))
                    .h(px(22.))
                    .bg(|| rgb(palette().hover))
                    .rounded(px(4.))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(5.))
                            .items_center()
                            .child(dynamic(|| glyph(Icon::Gauge, 11., palette().action)))
                            .child(text(display).font_family("Cascadia Mono").text_size(px(8.))),
                    ),
            )
            .child(dynamic(move || {
                let s = value.get();
                let r = runtime.get();
                let mut rows = view()
                    .w(px(340.))
                    .p(px(16.))
                    .gap(px(9.))
                    .bg(|| rgb(palette().surface))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(|| rgb(palette().border))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(heron_native_ui::heading(|| message("Performance monitor")))
                            .child(crate::app::action("Refresh", move || {
                                self.refresh.set(true)
                            })),
                    )
                    .child(text(display).text_size(px(12.)))
                    .child(
                        text(format!(
                            "{}    {:.1} / {:.1} GiB",
                            message("Memory"),
                            s.used as f64 / 1073741824.,
                            s.total as f64 / 1073741824.
                        ))
                        .text_size(px(11.)),
                    );
                let cores = view().flex_row().flex_wrap().gap(px(2.)).child(
                    s.cores
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            view()
                                .w(px(10.))
                                .h(px(30.))
                                .justify_end()
                                .bg(|| rgb(palette().sunken))
                                .tooltip(heron_native_ui::feedback::tip(text(format!(
                                    "CPU {} · {:.0}%",
                                    i + 1,
                                    v
                                ))))
                                .child(
                                    view()
                                        .h(px(0.3 * v.clamp(0., 100.)))
                                        .bg(|| rgb(palette().action)),
                                )
                        })
                        .collect::<Vec<_>>(),
                );
                rows = rows.child(cores);
                if let Some(r) = r {
                    rows = rows.child(
                        text(format!(
                            "{} · {} Hz · {} frames · {} XRUN",
                            r.state,
                            r.sample_rate.unwrap_or_default(),
                            r.output_buffer_size.unwrap_or_default(),
                            r.xruns
                        ))
                        .text_size(px(12.)),
                    );
                }
                for (name, free, total) in s.storage {
                    rows = rows.child(
                        text(format!(
                            "{}    {:.1} / {:.1} GiB {}",
                            message(if name == "Project" {
                                "Project"
                            } else {
                                "Recording swap directory"
                            }),
                            free as f64 / 1073741824.,
                            total as f64 / 1073741824.,
                            message("free")
                        ))
                        .text_size(px(11.)),
                    );
                }
                rows
            }))
    }
}
