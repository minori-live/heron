use super::{Shell, tour::Target};
use crate::{
    document::Edit,
    i18n::message,
    studio::{Dock, RightPanel, Session},
};

use heron_native_ui::{
    feedback,
    icons::{Icon, glyph},
    motion, palette,
};
use nsh_base::button;
use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
};
use std::rc::Rc;

pub(crate) fn window_controls() -> impl IntoElement {
    use nsh_core::desktop::WindowControl;
    view()
        .style_with(|s| {
            let inset = nsh_core::element::desktop::title_bar();
            if cfg!(target_os = "macos") || inset.right.0 > 0. {
                s.hidden()
            } else {
                s.flex_row().items_center().gap(px(4.)).h_full()
            }
        })
        .child(
            [
                (WindowControl::Minimize, Icon::Minus, "Minimize"),
                (WindowControl::Maximize, Icon::Maximize2, "Maximize"),
                (WindowControl::Close, Icon::X, "Close window"),
            ]
            .map(|(role, icon, name)| {
                let close = matches!(role, WindowControl::Close);
                view()
                    .group()
                    .w(px(32.))
                    .h(px(27.))
                    .rounded(px(6.))
                    .items_center()
                    .justify_center()
                    .window_control(role)
                    .accessible(true)
                    .label(message(name))
                    .style_with(motion::fast)
                    .hover(move |s| {
                        s.bg(move || {
                            if close {
                                rgb(palette().danger)
                            } else {
                                feedback::fill_hover()
                            }
                        })
                    })
                    .active(move |s| {
                        s.bg(move || {
                            if close {
                                rgb(palette().danger)
                            } else {
                                feedback::fill()
                            }
                        })
                    })
                    .child(hover_ink(
                        move |ink| glyph(icon, 12., ink).into_element(),
                        || palette().muted,
                        move || {
                            if close {
                                palette().danger_text
                            } else {
                                palette().text
                            }
                        },
                        || true,
                    ))
            })
            .into_iter()
            .collect::<Vec<_>>(),
        )
}

// The SVG contains its own fill/stroke. Blend the two inks independently
// of the button's background, without rebuilding either SVG on pointer moves.
fn hover_ink(
    render: impl Fn(u32) -> AnyElement + Copy + 'static,
    idle: impl Fn() -> u32 + 'static,
    hover: impl Fn() -> u32 + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let layer = || {
        view()
            .size(px(16.))
            .items_center()
            .justify_center()
            .style_with(motion::fast)
    };
    layer()
        .child(
            layer()
                .opacity(1.)
                .group_hover(move |s| s.style_when(enabled, |s| s.opacity(0.)))
                .child(dynamic(move || render(idle()))),
        )
        .child(
            layer()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .opacity(0.)
                .group_hover(move |s| s.style_when(enabled, |s| s.opacity(1.)))
                .child(dynamic(move || render(hover()))),
        )
}

fn toolbar_glyph(icon: Icon, ink: u32) -> AnyElement {
    let (path, size) = match icon {
        Icon::SkipBack => ("M3 4v16M20 5 9 12l11 7Z", 15.),
        Icon::Rewind => ("M11 5 2 12l9 7ZM22 5l-9 7 9 7Z", 15.),
        Icon::FastForward => ("M2 5l9 7-9 7ZM13 5l9 7-9 7Z", 15.),
        Icon::Play => ("M5 5Q5 2 8 3.5l12 7q2 1.5 0 3l-12 7Q5 22 5 19Z", 15.),
        Icon::Pause => ("M5 4h4v16H5ZM15 4h4v16h-4Z", 15.),
        Icon::Circle => ("M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0-20Z", 13.),
        _ => return glyph(icon, 15., ink).into_element(),
    };
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="{path}" fill="#{ink:06x}" stroke="#{ink:06x}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
    );
    svg(ImageSrc::svg_markup(&data))
        .w(px(size))
        .h(px(size))
        .into_element()
}
fn tool_button(active: impl Fn() -> bool + Copy + 'static) -> nsh_base::ButtonElement {
    button()
        .selected(active)
        .group()
        .cursor_pointer()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .border_color(rgba(0))
        .style_with(motion::fast)
        .focus_visible(feedback::focus_ring)
        .hover(move |s| {
            s.style_when(
                move || !active(),
                |s| {
                    s.bg(feedback::fill_hover)
                        .border_color(feedback::glass_edge)
                },
            )
        })
        .active(move |s| s.style_when(move || !active(), |s| s.bg(feedback::fill)))
}

fn tool(
    label: &'static str,
    icon: Icon,
    active: impl Fn() -> bool + Copy + 'static,
    ink: fn() -> u32,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let title = move || {
        message(if icon == Icon::Play && active() {
            "Stop"
        } else {
            label
        })
    };
    tool_button(active)
        .w(px(26.))
        .h(px(28.))
        .style_with(move |s| {
            if matches!(label, "Inspector" | "Cycle") && window().width.0 < 1280. {
                s.hidden()
            } else {
                s
            }
        })
        .bg(move || {
            if !active() {
                return rgba(0);
            }
            if label == "Record" {
                return rgb(palette().record);
            }
            rgba((ink() << 8) | 0x33)
        })
        .accessibility_label(move || Some(SharedString::from(title())))
        .tooltip(feedback::tip(text(title)))
        .on_press(press)
        .child(hover_ink(
            move |color| {
                toolbar_glyph(
                    if icon == Icon::Play && active() {
                        Icon::Pause
                    } else {
                        icon
                    },
                    color,
                )
            },
            move || {
                if icon == Icon::Circle && active() {
                    0xffffff
                } else if icon == Icon::Zap && !active() {
                    palette().subtle
                } else {
                    ink()
                }
            },
            || palette().text,
            move || !active(),
        ))
}
fn accent() -> u32 {
    palette().action
}
fn group() -> nsh_core::element::View {
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .p(|| px(if window().width.0 < 1280. { 1. } else { 2. }))
        .gap(px(1.))
        .rounded(px(10.))
        .border_1()
        .border_color(rgba(0))
        .bg(feedback::fill)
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
        .child(dynamic(move || toolbar_glyph(icon, palette().faint)))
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
    let tour = shell.tour;
    let body = view()
        .w(|| px(window().width.0.max(724.)))
        .h(px(54.))
        .flex_shrink_0()
        .on_layout(move |b: &Bounds<Points>| {
            if viewport.get_untracked() != b.size.width.0 {
                viewport.set(b.size.width.0);
            }
        })
        .flex_row()
        .items_center()
        .justify_between()
        .gap(|| {
            px(if window().width.0 < 1280. {
                5.
            } else {
                (window().width.0 * 0.0055).clamp(4., 10.)
            })
        })
        .px(|| px(if window().width.0 < 1280. { 8. } else { 12. }))
        .child(
            group()
                .on_layout(tour.track(Target::Inspector))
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
                .on_layout(tour.track(Target::Editors))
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
                .on_layout(tour.track(Target::Transport))
                .gap(px(2.))
                .child(unavailable("Rewind", Icon::Rewind))
                .child(unavailable("Fast forward", Icon::FastForward))
                .child(tool(
                    "Go to start",
                    Icon::SkipBack,
                    || false,
                    || palette().subtle,
                    cmd("transport.go-to-start"),
                ))
                .child(tool(
                    "Play",
                    Icon::Play,
                    move || transport.get() != 0,
                    accent,
                    move || head.perform_command("transport.toggle-playback"),
                ))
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
                    || 0xf2b45a, // --ui-signal-loop in both themes
                    cmd("transport.toggle-loop"),
                )),
        )
        .child(
            view()
                .on_layout(tour.track(Target::Musical))
                .child(crate::studio::musical_display(s.clone(), clock)),
        )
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
                    tool_button(move || count.get())
                        .style_with(|s| {
                            if window().width.0 < 1280. {
                                s.hidden()
                            } else {
                                s.w(px(26.)).h(px(28.))
                            }
                        })
                        .bg(move || {
                            rgba(if count.get() {
                                (accent() << 8) | 0x33
                            } else {
                                0
                            })
                        })
                        .tooltip(feedback::tip(text(|| message("Count-in"))))
                        .accessibility_label(message("Count-in"))
                        .on_press(move || count.set(!count.get_untracked()))
                        .child(
                            text("1234")
                                .font_family("Cascadia Mono")
                                .text_size(px(7.))
                                .font_weight(FontWeight::BOLD)
                                .style_with(motion::fast)
                                .group_hover(move |s| {
                                    s.style_when(
                                        move || !count.get(),
                                        |s| s.text_color(|| rgb(palette().text)),
                                    )
                                })
                                .text_color(move || rgb(accent())),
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
                .on_layout(tour.track(Target::Tools))
                .child(unavailable("List editors", Icon::List))
                .child(tool(
                    "Notes",
                    Icon::NotebookTabs,
                    move || p.right.get() == Some(RightPanel::Notes),
                    accent,
                    move || toggle(p.right, RightPanel::Notes),
                ))
                .child(unavailable("Loop browser", Icon::ListMusic))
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
        .border_color(|| rgb(palette().border))
        .bg(|| rgb(palette().surface))
        .child(scroll().horizontal().w_full().h(px(54.)).child(body))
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
            feedback::ghost(button())
                .min_h(px(20.))
                .px(px(4.))
                .rounded(px(4.))
                .justify_center()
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
