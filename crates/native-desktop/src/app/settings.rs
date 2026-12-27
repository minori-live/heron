use super::Shell;
use crate::{
    app::{action, welcome},
    audio::AudioSession,
    diagnostics::Diagnostics,
    i18n::message,
    studio::Tab,
};
use heron_dsp_runtime::protocol::AudioRuntime;
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
mod navigation;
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
    Project,
    Appearance,
    Mixer,
    Shortcuts,
}

const CATEGORIES: [(&str, &str, Icon, Page); 7] = [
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
    ("Project", "Session definition", Icon::Folder, Page::Project),
];
const PAGES: [(Page, usize, &str, &str); 12] = [
    (Page::Engine, 0, "Engine", "Worker and blocking threads"),
    (
        Page::Updates,
        0,
        "Application updates",
        "Check for and install new versions of Heron.",
    ),
    (
        Page::Devices,
        1,
        "Devices",
        "Host, hardware I/O and latency",
    ),
    (Page::Recording, 1, "Recording", "Swap, format and recovery"),
    (Page::MidiGeneral, 2, "General", "Center C and note labels"),
    (
        Page::MidiInput,
        2,
        "Input & sync",
        "Ports, timing and MIDI Clock",
    ),
    (
        Page::MidiControls,
        2,
        "MIDI Controls",
        "Hardware mappings and transform curves",
    ),
    (
        Page::Plugins,
        3,
        "Audio plug-ins",
        "Discovery and compatibility",
    ),
    (Page::Project, 6, "General", "Identity and session format"),
    (Page::Appearance, 4, "General", "Light, dark and system"),
    (Page::Mixer, 4, "Mixer", "Meter hold and return"),
    (Page::Shortcuts, 5, "Shortcuts", "Keyboard and MIDI control"),
];
fn info(page: Page) -> (Page, usize, &'static str, &'static str) {
    *PAGES.iter().find(|v| v.0 == page).unwrap()
}

pub(super) fn eyebrow(label: &'static str, accent: bool) -> nsh_core::element::Text {
    text(move || message(label).to_uppercase())
        .text_size(px(7.))
        .letter_spacing(px(0.56))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || {
            rgb(if accent {
                palette().accent
            } else {
                palette().subtle
            })
        })
}

pub(super) fn small_action(
    label: &'static str,
    primary: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    nsh_base::button()
        .min_h(px(24.))
        .rounded(px(10.))
        .px(px(12.))
        .items_center()
        .justify_center()
        .border_1()
        .border_color(move || {
            rgb(if primary {
                palette().emphasis
            } else {
                palette().border
            })
        })
        .bg(move || {
            rgb(if primary {
                palette().emphasis
            } else {
                palette().daw_raised
            })
        })
        .hover(move |s| {
            s.bg(rgb(if primary {
                palette().emphasis_hover
            } else {
                palette().daw_hover
            }))
        })
        .app_class("active:opacity-75 disabled:opacity-55 focus-visible:outline-2")
        .accessibility_label(message(label))
        .on_press(press)
        .child(
            crate::i18n::caption(label)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(8.))
                .text_color(move || {
                    rgb(if primary {
                        palette().emphasis_text
                    } else {
                        palette().daw_text
                    })
                }),
        )
}

// UiSettingsNavigator remaps generic form text to the compact DAW scale.
pub(crate) fn settings_choice(
    standard: bool,
    label: String,
    options: Vec<(String, String)>,
    selected: String,
    change: impl Fn(String) + 'static,
) -> impl IntoElement {
    heron_native_ui::choice_with_trigger(
        label,
        options,
        move || selected.clone(),
        move |title| {
            view()
                .w_full()
                .h(px(if standard { 40. } else { 32. }))
                .px(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(|| rgb(palette().border))
                .bg(|| rgb(palette().daw_hover))
                .flex_row()
                .gap(px(6.))
                .items_center()
                .tooltip(text(move || title.get()).max_w(px(360.)).into_element())
                .child(
                    text(move || title.get())
                        .text_size(px(if standard { 9. } else { 8. }))
                        .truncate()
                        .flex_1(),
                )
                .child(dynamic(|| glyph(Icon::ChevronDown, 12., palette().muted)))
        },
        move |key| change(key.to_owned()),
    )
}

fn intro(page: Page) -> (&'static str, &'static str) {
    match page {
        Page::Project => (
            "General",
            "Parameters stored inside this project and shared wherever it is opened.",
        ),
        Page::Devices => (
            "Devices",
            "Choose the host API, audio devices, and real-time I/O buffer.",
        ),
        Page::Engine => (
            "Runtime scheduling",
            "Bound embedded runtime concurrency without changing the real-time callback. Changes take effect the next time the application starts.",
        ),
        Page::Updates => (
            "Application updates",
            "Check for and install new versions of Heron.",
        ),
        Page::Recording => (
            "Recording",
            "Capture stays in machine-local swap until a successful project archive save.",
        ),
        Page::MidiGeneral => (
            "General",
            "Choose how MIDI pitches are labeled across the piano roll and editors.",
        ),
        Page::MidiInput => (
            "MIDI input and external clock",
            "Connect controllers to Instrument tracks, correct input timing, and optionally follow one external MIDI Clock source.",
        ),
        Page::MidiControls => (
            "Hardware control mappings",
            "Connect physical controls to Heron commands, the ordered Mixer, and stable plug-in parameters.",
        ),
        Page::Plugins => (
            "Audio plug-ins",
            "Review the plug-ins Heron discovered and rebuild the catalog after installing or removing one.",
        ),
        Page::Appearance => (
            "General",
            "Choose a comfortable workspace for long editing and mixing sessions.",
        ),
        Page::Mixer => (
            "Mixer meters",
            "Control how channel peaks remain visible and return after transients.",
        ),
        Page::Shortcuts => (
            "Keyboard & MIDI shortcuts",
            "Assign keyboard combinations, MIDI notes, and MIDI control-change messages to application commands.",
        ),
    }
}

fn body(page: Signal<Page>, content: impl IntoElement) -> impl IntoElement {
    let heading = dynamic(move || {
        let page = page.get();
        let (_, i, label, _) = info(page);
        let (title, description) = intro(page);
        view()
            .max_w(px(900.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(eyebrow(CATEGORIES[i].0, true))
                    .child(
                        text("/")
                            .text_size(px(7.))
                            .text_color(|| rgb(palette().faint)),
                    )
                    .child(eyebrow(
                        if page == Page::MidiControls {
                            "Controls"
                        } else {
                            label
                        },
                        true,
                    )),
            )
            .child(
                text(move || message(title))
                    .mt(px(10.))
                    .mb(px(5.))
                    .text_size(px(28.))
                    .letter_spacing(px(-0.84))
                    .line_height(px(33.6))
                    .font_weight(FontWeight(750)),
            )
            .child(welcome::copy(description, 9.).line_height(px(13.5)))
    });
    let content = view()
        .style_with(|s| s.px(px((window().width.0 * 0.045).clamp(30., 68.))))
        .pt(px(50.))
        .pb(px(60.))
        .child(heading)
        .child(
            view()
                .max_w(px(900.))
                .mt(px(25.))
                .border_t_1()
                .border_color(|| rgb(palette().border))
                .child(content),
        );
    navigation::layout(page, content)
}

pub(super) fn project(
    tab: Signal<Tab>,
    live: Signal<bool>,
    actions: impl IntoElement,
    content: impl IntoElement,
) -> impl IntoElement {
    view()
        .flex_1()
        .min_h(px(0.))
        .bg(|| rgb(palette().daw_canvas))
        .text_color(|| rgb(palette().daw_text))
        .child(navigation::header(true, tab, live, actions))
        .child(body(signal(Page::Project), content))
}

pub(crate) fn form_row(
    title: &'static str,
    hint: &'static str,
    content: impl IntoElement,
) -> impl IntoElement {
    section(None, title, hint, content)
}

pub(super) fn section(
    kicker: Option<&'static str>,
    title: &'static str,
    hint: &'static str,
    content: impl IntoElement,
) -> impl IntoElement {
    view()
        .py(px(25.))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .style_with(|s| {
            if window().width.0 >= 1120. {
                s.flex_row().gap(px(48.))
            } else {
                s.gap(px(17.))
            }
        })
        .child(
            view()
                .style_with(|s| {
                    if window().width.0 >= 1120. {
                        s.w(px(230.)).flex_shrink_0()
                    } else {
                        s
                    }
                })
                .child(kicker.map(|label| {
                    view()
                        .mb(px(7.))
                        .child(eyebrow(label, true).line_height(px(8.)))
                }))
                .child(
                    text(move || message(title))
                        .mb(px(6.))
                        .text_size(px(11.))
                        .letter_spacing(px(-0.11))
                        .font_weight(FontWeight::BOLD),
                )
                .child(welcome::copy(hint, 9.).line_height(px(13.5))),
        )
        .child(
            view()
                .min_w(px(0.))
                .style_with(|s| {
                    if window().width.0 >= 1120. {
                        s.flex_1()
                    } else {
                        s
                    }
                })
                .child(content),
        )
}

pub(super) fn panel(
    shell: Rc<Shell>,
    audio: Arc<AudioSession>,
    mode: Signal<String>,
    diagnostics: Arc<Diagnostics>,
    runtime: Signal<Option<AudioRuntime>>,
) -> impl IntoElement {
    let page = signal(Page::Devices);
    let apply = signal(0u64);
    let can_apply = signal(false);
    let starting = signal(false);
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
        .child(midi);
    let input_audio = audio.clone();
    let engine = audio.clone();
    let record = shell.studio.clone();
    let on = move |p| tab.get() == Tab::Settings && page.get() == p;
    let content = view()
        .child(when(
            move || on(Page::Devices),
            move || {
                view()
                    .disabled(move || live.get() && !ready.get())
                    .child(crate::devices::panel(
                        apply,
                        can_apply,
                        starting,
                        device_audio.clone(),
                        device_studio.clone(),
                        runtime,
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
            move || crate::midi_preferences::notation(status),
        ))
        .child(when(
            move || on(Page::MidiInput),
            move || crate::midi_preferences::panel(input_audio.clone(), status),
        ))
        .child(midi)
        .child(when(
            move || on(Page::Plugins),
            move || {
                view()
                    .gap_2()
                    .child(super::catalog::panel(status))
                    .child(crate::editor::panel(editor.clone()))
                    .child(action("Spectrum analysis", move || analysis.set(true)))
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
                    .child(form_row(
                        "Color theme",
                        "Changes apply immediately across every project and are remembered on this device.",
                        super::appearance::themes(mode, status),
                    ))
                    .child(form_row(
                        "Language",
                        "Menus, dialogs, mixer, studio, and settings copy update immediately across the app.",
                        crate::i18n::preferences(status),
                    ))
                    .child(form_row(
                        "Crash reports",
                        "Choose whether to help improve Heron by sharing diagnostics.",
                        diagnostics.preferences(status),
                    ))
                    .child(form_row(
                        "Tutorials",
                        "Control whether unfinished product tutorials start automatically.",
                        view().gap(px(5.)).child(tour.preference()).child(welcome::copy(
                            "You can always replay it manually from the Help menu.",
                            9.,
                        )),
                    ))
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
        .text_color(|| rgb(palette().daw_text))
        .child(navigation::header(
            false,
            tab,
            live,
            dynamic(move || {
                if page.get() == Page::Devices {
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .items_center()
                        .child(small_action("Cancel", false, move || tab.set(Tab::Arrange)))
                        .child(
                            small_action(
                                if starting.get() {
                                    "Starting engine…"
                                } else {
                                    "Apply audio"
                                },
                                true,
                                move || apply.update(|v| *v += 1),
                            )
                            .disabled(move || {
                                starting.get() || !can_apply.get() || (live.get() && !ready.get())
                            }),
                        )
                        .into_element()
                } else {
                    small_action("Done", true, move || tab.set(Tab::Arrange)).into_element()
                }
            }),
        ))
        .child(body(page, content))
}
