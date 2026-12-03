use super::Shell;
use crate::{
    app::{action, welcome},
    audio::AudioSession,
    diagnostics::Diagnostics,
    i18n::message,
    studio::Tab,
};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_base::button;
use nsh_core::prelude::*;
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Engine,
    Updates,
    Devices,
    Recording,
    MidiGeneral,
    MidiInput,
    MidiControls,
    Plugins,
    Analysis,
    Appearance,
    Mixer,
    Shortcuts,
}

const CATEGORIES: [(&str, &str, Icon, Page); 6] = [
    ("System", "Runtime", Icon::Gauge, Page::Engine),
    ("Audio", "Signal path", Icon::AudioLines, Page::Devices),
    (
        "MIDI",
        "Notation and controllers",
        Icon::EighthNote,
        Page::MidiGeneral,
    ),
    ("Plugins", "Discovery", Icon::Plug, Page::Plugins),
    ("Display", "Workspace", Icon::Palette, Page::Appearance),
    ("Keyboard", "Shortcuts", Icon::Keyboard, Page::Shortcuts),
];
const PAGES: [(Page, usize, &str, &str); 12] = [
    (Page::Engine, 0, "Engine", "Async workers and IPC egress"),
    (Page::Updates, 0, "Updates", ""),
    (
        Page::Devices,
        1,
        "Devices",
        "Host, hardware I/O and latency",
    ),
    (Page::Recording, 1, "Recording", "Swap, format and recovery"),
    (Page::MidiGeneral, 2, "General", "Center C and note labels"),
    (Page::MidiInput, 2, "Input", "MIDI input timing"),
    (Page::MidiControls, 2, "Controls", "MIDI control mappings"),
    (
        Page::Plugins,
        3,
        "Audio plug-ins",
        "Discovery and compatibility",
    ),
    (Page::Analysis, 3, "Analysis", "Spectrum analysis"),
    (Page::Appearance, 4, "General", "Light, dark and system"),
    (Page::Mixer, 4, "Mixer", "Meter hold and return"),
    (Page::Shortcuts, 5, "Shortcuts", "Keyboard and MIDI control"),
];
fn info(page: Page) -> (Page, usize, &'static str, &'static str) {
    *PAGES.iter().find(|v| v.0 == page).unwrap()
}

pub(super) fn section(title: &'static str, content: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(12.))
        .p(px(18.))
        .rounded(px(8.))
        .border_1()
        .border_color(|| rgb(palette().border))
        .bg(|| rgb(palette().surface))
        .child(
            text(move || message(title))
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(content)
}

pub(super) fn rail_button(
    label: &'static str,
    icon: Icon,
    selected: impl Fn() -> bool + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let selected = Rc::new(selected);
    let style = selected.clone();
    button()
        .style_with(move |s| if style() { s.shadow_sm() } else { s })
        .h(px(34.))
        .w_full()
        .px(px(10.))
        .rounded(px(5.))
        .bg(move || {
            rgb(if selected() {
                palette().daw_raised
            } else {
                palette().daw_panel
            })
        })
        .accessibility_label(message(label))
        .on_press(press)
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(9.))
                .items_center()
                .child(dynamic(move || glyph(icon, 16., palette().muted)))
                .child(
                    text(move || message(label))
                        .text_size(px(9.))
                        .text_color(|| rgb(palette().text)),
                ),
        )
}

pub(super) fn header(
    label: &'static str,
    tab: Signal<Tab>,
    actions: impl IntoElement,
) -> impl IntoElement {
    view()
        .h(px(60.))
        .flex_shrink_0()
        .px(px(16.))
        .flex_row()
        .items_center()
        .gap(px(14.))
        .bg(|| rgb(palette().surface))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .child(
            button()
                .w(px(32.))
                .h(px(26.))
                .rounded(px(13.))
                .bg(|| rgb(palette().sunken))
                .items_center()
                .justify_center()
                .accessibility_label(message("Back"))
                .on_press(move || tab.set(Tab::Arrange))
                .child(dynamic(|| glyph(Icon::ArrowLeft, 15., palette().text))),
        )
        .child(
            view()
                .flex_1()
                .gap(px(3.))
                .child(
                    text(move || {
                        if label == "System settings" {
                            "HERON / SYSTEM"
                        } else {
                            "HERON / PROJECT"
                        }
                    })
                    .text_size(px(8.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(|| rgb(palette().accent)),
                )
                .child(
                    text(move || message(label))
                        .text_size(px(16.))
                        .font_weight(FontWeight::BOLD),
                ),
        )
        .child(actions)
}

pub(super) fn panel(
    shell: Rc<Shell>,
    audio: Arc<AudioSession>,
    mode: Signal<String>,
    diagnostics: Arc<Diagnostics>,
) -> impl IntoElement {
    let page = signal(Page::Devices);
    let apply = signal(0u64);
    let can_apply = signal(false);
    let tab = shell.tab;
    let status = shell.status;
    let live = shell.live;
    let ready = shell.live_ready;
    let device_studio = shell.studio.clone();
    let device_audio = audio.clone();
    let editor = shell.editor.clone();
    let updates = shell.updates.as_ref().map(|u| {
        let idle = Rc::downgrade(&shell);
        let request = idle.clone();
        u.panel(
            move || idle.upgrade().is_some_and(|s| s.update_idle()),
            move || {
                if let Some(s) = request.upgrade() {
                    s.request(super::Destination::Install);
                }
            },
        )
    });
    let shortcuts = shell.shortcuts;
    let tour = shell.tour;
    let analysis = shell.analysis_open;
    let rail = view()
        .style_with(|s| {
            s.w(px(if window().width.0 <= 1120. {
                150.
            } else {
                174.
            }))
        })
        .flex_shrink_0()
        .bg(|| rgb(palette().daw_panel))
        .border_r_1()
        .border_color(|| rgb(palette().border))
        .px(px(11.))
        .py(px(24.))
        .gap_1()
        .child(heron_native_ui::caption(|| {
            message("Settings").to_uppercase()
        }))
        .child(
            CATEGORIES
                .into_iter()
                .enumerate()
                .map(|(i, (label, _, icon, first))| {
                    rail_button(
                        label,
                        icon,
                        move || info(page.get()).1 == i,
                        move || page.set(first),
                    )
                })
                .collect::<Vec<_>>(),
        );
    let rail = rail.child(
        text(concat!("HERON / BUILD ", env!("CARGO_PKG_VERSION")))
            .mt(px(20.))
            .pl(px(8.))
            .text_size(px(7.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(|| rgb(palette().subtle)),
    );
    let sub = dynamic(move || {
        let i = info(page.get()).1;
        view()
            .style_with(|s| {
                s.w(px(if window().width.0 <= 1120. {
                    174.
                } else {
                    194.
                }))
            })
            .flex_shrink_0()
            .bg(|| rgb(palette().daw_surface))
            .border_r_1()
            .border_color(|| rgb(palette().border))
            .px(px(11.))
            .py(px(24.))
            .gap(px(5.))
            .child(heron_native_ui::caption(move || {
                message(CATEGORIES[i].0).to_uppercase()
            }))
            .child(
                text(move || message(CATEGORIES[i].1))
                    .mb(px(12.))
                    .px(px(9.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                PAGES
                    .into_iter()
                    .filter(|(_, category, _, _)| *category == i)
                    .map(|(id, _, label, desc)| {
                        button()
                            .style_with(move |s| if id == page.get() { s.shadow_sm() } else { s })
                            .min_h(px(45.))
                            .px(px(9.))
                            .rounded(px(7.))
                            .bg(move || {
                                rgb(if id == page.get() {
                                    palette().daw_raised
                                } else {
                                    palette().daw_surface
                                })
                            })
                            .on_press(move || page.set(id))
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(dynamic(move || {
                                        glyph(
                                            match id {
                                                Page::Devices => Icon::Cable,
                                                Page::Recording => Icon::CircleDot,
                                                Page::MidiControls => Icon::SlidersHorizontal,
                                                Page::Mixer => Icon::Gauge,
                                                _ => CATEGORIES[i].2,
                                            },
                                            16.,
                                            palette().muted,
                                        )
                                    }))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .gap(px(4.))
                                            .child(
                                                text(move || message(label))
                                                    .text_size(px(9.))
                                                    .font_weight(FontWeight::SEMIBOLD),
                                            )
                                            .child(welcome::copy(desc, 7.)),
                                    ),
                            )
                    })
                    .collect::<Vec<_>>(),
            )
    });
    let keys = shell.clone();
    let midi = crate::studio::midi_control::panel(
        shell.studio.clone(),
        live,
        move || tab.get() == Tab::Settings && page.get() == Page::MidiControls,
        Rc::new(move |id| keys.command(id)),
    );
    let midi = view()
        .style_with(move |s| {
            if page.get() == Page::MidiControls {
                s
            } else {
                s.hidden()
            }
        })
        .child(section("MIDI controls", midi));
    let input_audio = audio.clone();
    let general = audio.clone();
    let engine = audio.clone();
    let record = shell.studio.clone();
    let on = move |p| tab.get() == Tab::Settings && page.get() == p;
    let body = view()
        .style_with(|s| {
            s.px(px((window().width.0 * 0.045).clamp(30., 68.)))
                .pt(px(38.))
                .pb(px(60.))
        })
        .gap(px(16.))
        .child(heron_native_ui::caption(move || {
            let (_, i, label, _) = info(page.get());
            format!(
                "{}   /   {}",
                message(CATEGORIES[i].0).to_uppercase(),
                message(label).to_uppercase()
            )
        }))
        .child(
            text(move || message(info(page.get()).2))
                .text_size(px(26.))
                .font_weight(FontWeight::BOLD),
        )
        .child(when(
            move || on(Page::Devices),
            move || {
                view()
                    .disabled(move || live.get() && !ready.get())
                    .child(crate::devices::panel(
                        apply,
                        can_apply,
                        device_audio.clone(),
                        device_studio.clone(),
                        status,
                    ))
            },
        ))
        .child(when(
            move || on(Page::Engine),
            move || super::runtime_settings::engine(engine.clone(), status),
        ))
        .child(when(
            move || on(Page::Recording),
            move || super::runtime_settings::recording(record.clone(), status),
        ))
        .child(when(
            move || on(Page::MidiGeneral),
            move || {
                view()
                    .gap(px(20.))
                    .child(crate::midi_preferences::notation(status))
                    .child(crate::midi_preferences::panel(
                        general.clone(),
                        false,
                        status,
                    ))
            },
        ))
        .child(when(
            move || on(Page::MidiInput),
            move || crate::midi_preferences::panel(input_audio.clone(), true, status),
        ))
        .child(midi)
        .child(when(
            move || on(Page::Plugins),
            move || {
                view()
                    .gap_2()
                    .child(super::catalog::panel(status))
                    .child(crate::editor::panel(editor.clone()))
            },
        ))
        .child(when(
            move || on(Page::Analysis),
            move || {
                section(
                    "Analysis",
                    action("Spectrum analysis", move || analysis.set(true)),
                )
            },
        ))
        .child(when(
            move || on(Page::Mixer),
            heron_native_ui::strip::meter_preferences,
        ))
        .child(when(
            move || on(Page::Appearance),
            move || {
                view()
                    .gap(px(14.))
                    .child(section(
                        "Appearance",
                        view()
                            .gap(px(18.))
                            .child(super::appearance::themes(mode, status))
                            .child(crate::i18n::preferences(status)),
                    ))
                    .child(section("Diagnostics", diagnostics.preferences(status)))
                    .child(section("Tutorials", tour.preference()))
            },
        ))
        .child(when(
            move || on(Page::Shortcuts),
            move || shortcuts.settings(status),
        ))
        .child(
            view()
                .style_with(move |s| {
                    if page.get() == Page::Updates {
                        s
                    } else {
                        s.hidden()
                    }
                })
                .child(if updates.is_none() {
                    Some(welcome::copy(
                        "Updates are managed by your installation.",
                        13.,
                    ))
                } else {
                    None
                })
                .child(updates),
        );
    view()
        .flex_1()
        .min_h(px(0.))
        .style_with(move |s| {
            if tab.get() == Tab::Settings {
                s
            } else {
                s.hidden()
            }
        })
        .bg(|| rgb(palette().daw_canvas))
        .child(header(
            "System settings",
            tab,
            dynamic(move || {
                if page.get() == Page::Devices {
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .items_center()
                        .child(action("Cancel", move || tab.set(Tab::Arrange)))
                        .child(
                            button()
                                .h(px(26.))
                                .px(px(14.))
                                .rounded(px(14.))
                                .items_center()
                                .justify_center()
                                .disabled(move || !can_apply.get() || (live.get() && !ready.get()))
                                .bg(|| rgb(palette().text))
                                .on_press(move || apply.update(|v| *v += 1))
                                .child(
                                    text(|| message("Apply audio"))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(|| rgb(palette().canvas)),
                                ),
                        )
                        .into_element()
                } else {
                    action("Done", move || tab.set(Tab::Arrange)).into_element()
                }
            }),
        ))
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .flex_row()
                .child(rail)
                .child(sub)
                .child(scroll().flex_1().min_w(px(0.)).child(body)),
        )
}
