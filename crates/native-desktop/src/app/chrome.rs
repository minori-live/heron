use super::Shell;
use crate::{
    document::Edit,
    i18n::message,
    studio::{Dock, RightPanel, Session},
};

use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_base::button;
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) fn window_controls() -> impl IntoElement {
    use nsh_core::desktop::WindowControl;
    view()
        .style_with(|s| {
            let inset = nsh_core::element::desktop::title_bar();
            if cfg!(target_os = "macos") || inset.right.0 > 0. {
                s.hidden()
            } else {
                s.flex_row().h_full()
            }
        })
        .child(
            [
                (WindowControl::Minimize, Icon::Minus, "Minimize"),
                (WindowControl::Maximize, Icon::Maximize2, "Maximize"),
                (WindowControl::Close, Icon::X, "Close window"),
            ]
            .map(|(role, icon, name)| {
                view()
                    .w(px(44.))
                    .h_full()
                    .items_center()
                    .justify_center()
                    .window_control(role)
                    .accessible(true)
                    .label(message(name))
                    .app_class("hover:bg-neutral-500/15")
                    .child(dynamic(move || glyph(icon, 12., palette().muted)))
            })
            .into_iter()
            .collect::<Vec<_>>(),
        )
}
fn tool(
    label: &'static str,
    icon: Icon,
    active: impl Fn() -> bool + Copy + 'static,
    ink: fn() -> u32,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .w(px(26.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .bg(move || {
            rgb(if active() {
                palette().track_selected
            } else {
                palette().sunken
            })
        })
        .accessibility_label(message(label))
        .tooltip(text(move || message(label)).into_element())
        .on_press(press)
        .child(dynamic(move || glyph(icon, 15., ink())))
}
fn accent() -> u32 {
    palette().action
}
fn group() -> nsh_core::element::View {
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .p(px(2.))
        .gap(px(1.))
        .rounded(px(6.))
        .border_1()
        .border_color(|| rgb(palette().sunken))
        .bg(|| rgb(palette().sunken))
}
fn unavailable(label: &'static str, icon: Icon) -> impl IntoElement {
    button()
        .disabled(true)
        .style_with(|s| {
            if window().width.0 < 1280. {
                s.hidden()
            } else {
                s.w(px(26.)).h(px(28.))
            }
        })
        .items_center()
        .justify_center()
        .accessibility_label(message(label))
        .child(dynamic(move || glyph(icon, 15., palette().faint)))
}
fn toggle<T: Copy + PartialEq + 'static>(signal: Signal<Option<T>>, v: T) {
    signal.set((signal.get_untracked() != Some(v)).then_some(v));
}
pub(super) fn topbar(
    shell: Rc<Shell>,
    clock: Signal<String>,
    transport: Signal<u32>,
) -> impl IntoElement {
    let s = shell.studio.clone();
    let p = s.panels;
    let state = s.state;
    let cmd = |id: &'static str| {
        let shell = shell.clone();
        move || shell.command(id)
    };
    let metro = s.clone();
    let gain = s.clone();
    let head = s.clone();
    let meters = s.meters;
    let count = s.count_in;
    let cycle = s.cycle;
    let latency = s.low_latency;
    let enabled = move || {
        state.with(|snap| {
            snap.as_ref()
                .is_some_and(|s| s.channels.iter().any(|c| c.id == "metronome" && !c.muted))
        })
    };
    let master_handle =
        heron_audio_host::runtime::embedded::EmbeddedAudioHost::mixer_channel_handle("master");
    let meter = move || {
        meters.with(|m| {
            m.iter()
                .find(|m| m.runtime_handle == master_handle)
                .map_or(0., |m| m.post_left.max(m.post_right))
                .clamp(0., 1.)
        })
    };
    let viewport = signal(1120f32);
    let body = view()
        .on_layout(move |b: &Bounds<Points>| {
            if viewport.get_untracked() != b.size.width.0 {
                viewport.set(b.size.width.0);
            }
        })
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .px(px(8.))
        .child(
            group()
                .child(tool(
                    "Inspector",
                    Icon::SlidersHorizontal,
                    move || p.inspector.get(),
                    accent,
                    move || p.inspector.set(!p.inspector.get_untracked()),
                ))
                .child(unavailable("Download manager", Icon::Download)),
        )
        .child(
            group()
                .child(unavailable("Smart Controls", Icon::Gauge))
                .child(tool(
                    "Mixer",
                    Icon::PanelBottom,
                    move || p.dock.get() == Some(Dock::Mixer),
                    accent,
                    move || toggle(p.dock, Dock::Mixer),
                ))
                .child(tool(
                    "Piano roll",
                    Icon::Pencil,
                    move || p.dock.get() == Some(Dock::PianoRoll),
                    accent,
                    move || toggle(p.dock, Dock::PianoRoll),
                )),
        )
        .child(
            group()
                .child(unavailable("Rewind", Icon::Rewind))
                .child(unavailable("Fast forward", Icon::FastForward))
                .child(tool(
                    "Go to start",
                    Icon::SkipBack,
                    || false,
                    accent,
                    cmd("transport.go-to-start"),
                ))
                .child(dynamic(move || {
                    let run = transport.get() != 0;
                    let head = head.clone();
                    tool(
                        if run { "Stop" } else { "Play" },
                        if run { Icon::Pause } else { Icon::Play },
                        move || run,
                        || palette().meter,
                        move || head.perform_command("transport.toggle-playback"),
                    )
                }))
                .child(tool(
                    "Record",
                    Icon::Circle,
                    move || transport.get() >= 2,
                    || palette().record,
                    cmd("recording.toggle"),
                ))
                .child(unavailable("Capture recording", Icon::CircleDashed))
                .child(tool(
                    "Cycle",
                    Icon::Repeat2,
                    move || cycle.get(),
                    || palette().warning,
                    cmd("transport.toggle-loop"),
                )),
        )
        .child(crate::studio::musical_display(s.clone(), clock))
        .child(
            group()
                .child(tool(
                    "Low Latency Mode",
                    Icon::Zap,
                    move || latency.get(),
                    || palette().meter,
                    cmd("transport.low-latency"),
                ))
                .child(unavailable("Varispeed", Icon::Gauge))
                .child(unavailable("Tuner", Icon::AudioLines))
                .child(unavailable("Solo", Icon::Volume2)),
        )
        .child(
            group()
                .child(
                    button()
                        .w(px(33.))
                        .h(px(31.))
                        .items_center()
                        .justify_center()
                        .tooltip(text(|| message("Count-in")).into_element())
                        .accessibility_label(message("Count-in"))
                        .on_press(move || count.set(!count.get_untracked()))
                        .child(
                            text("1234")
                                .text_size(px(10.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || {
                                    rgb(if count.get() {
                                        palette().accent
                                    } else {
                                        palette().muted
                                    })
                                }),
                        ),
                )
                .child(tool(
                    "Metronome",
                    Icon::BellRing,
                    enabled,
                    accent,
                    move || {
                        metro.edit(Edit::Muted {
                            id: "metronome".into(),
                            enabled: enabled(),
                        })
                    },
                )),
        )
        .child(heron_native_ui::master::gain(
            viewport,
            message("Master volume"),
            move || {
                state.with(|s| {
                    s.as_ref()
                        .and_then(|s| s.channels.iter().find(|c| c.id == "master"))
                        .map_or(0., |c| c.gain_db)
                })
            },
            meter,
            s.master_preview(),
            move |gain_db| {
                gain.edit(Edit::Gain {
                    id: "master".into(),
                    gain_db,
                })
            },
        ))
        .child(
            group()
                .child(unavailable("List editors", Icon::List))
                .child(tool(
                    "Notes",
                    Icon::NotebookTabs,
                    move || p.right.get() == Some(RightPanel::Notes),
                    accent,
                    move || toggle(p.right, RightPanel::Notes),
                ))
                .child(tool(
                    "Media browser",
                    Icon::Library,
                    move || p.right.get() == Some(RightPanel::Media),
                    accent,
                    move || toggle(p.right, RightPanel::Media),
                )),
        );
    view()
        .h(px(56.))
        .flex_shrink_0()
        .justify_center()
        .overflow_hidden()
        .border_b_1()
        .border_color(|| rgb(palette().strong))
        .bg(|| rgb(palette().surface))
        .child(body)
}

pub(super) fn status_line(
    s: Rc<Session>,
    status: Signal<String>,
    runtime: Signal<Option<heron_dsp_runtime::protocol::AudioRuntime>>,
    monitor: super::performance::Monitor,
    tab: Signal<crate::studio::Tab>,
) -> impl IntoElement {
    let busy = s.busy;
    let field =
        |label: &'static str,
         extract: fn(&heron_dsp_runtime::protocol::AudioRuntime) -> Option<String>| {
            text(move || {
                runtime.with(|r| {
                    format!(
                        "{} {}",
                        message(label),
                        r.as_ref().and_then(extract).unwrap_or_else(|| "—".into())
                    )
                })
            })
            .font_family("Cascadia Mono")
            .text_size(px(8.))
            .text_color(|| rgb(palette().muted))
        };
    view()
        .h(px(25.))
        .px(px(10.))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .gap(px(15.))
        .bg(|| rgb(palette().sunken))
        .border_t_1()
        .border_color(|| rgb(palette().border))
        .child(
            button()
                .on_press(move || tab.set(crate::studio::Tab::Settings))
                .child(
                    text(move || {
                        runtime.with(|r| {
                            message(if r.as_ref().is_some_and(|s| s.state == "running") {
                                "Audio running"
                            } else {
                                "Audio stopped"
                            })
                        })
                    })
                    .text_size(px(10.)),
                ),
        )
        .child(field("Rate", |r| {
            r.sample_rate.map(|n| format!("{} kHz", n as f64 / 1000.))
        }))
        .child(field("Buffer", |r| {
            r.output_buffer_size.map(|n| n.to_string())
        }))
        .child(field("RTL", |r| {
            r.estimated_round_trip_latency_ms
                .map(|n| format!("{n:.1} ms"))
        }))
        .child(
            text(move || {
                if busy.get() && status.get().is_empty() {
                    message("Working…")
                } else {
                    status.get()
                }
            })
            .flex_1()
            .truncate()
            .text_size(px(11.))
            .text_color(|| rgb(palette().muted)),
        )
        .child(field("XRUN", |r| Some(r.xruns.to_string())))
        .child(monitor.widget(runtime))
}
