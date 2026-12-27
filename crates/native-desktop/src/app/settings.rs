use super::{Shell, dialog};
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
    (Page::Engine, 0, "Engine", "Worker and blocking threads"),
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

// The category rail and the page tabs keep navigation usable alongside a
// two-column form. At small widths the rail becomes a horizontal strip.
fn categories(page: Signal<Page>) -> impl IntoElement {
    let compact = computed(|| window().width.0 < 680.);
    dynamic(move || {
        let horizontal = compact.get();
        let entries = CATEGORIES
            .into_iter()
            .enumerate()
            .map(|(i, (label, hint, icon, first))| {
                let active = move || info(page.get()).1 == i;
                button()
                    .min_h(px(if horizontal { 32. } else { 38. }))
                    .flex_shrink_0()
                    .px(px(10.))
                    .rounded(px(6.))
                    .justify_center()
                    .selected(active)
                    .app_class("focus-visible:outline-2 hover:opacity-80 active:opacity-70")
                    .bg(move || {
                        rgb(if active() {
                            palette().daw_raised
                        } else {
                            palette().daw_panel
                        })
                    })
                    .accessibility_label(message(label))
                    .tooltip(text(move || message(hint)).into_element())
                    .on_press(move || page.set(first))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(10.))
                            .items_center()
                            .child(dynamic(move || {
                                glyph(
                                    icon,
                                    16.,
                                    if active() {
                                        palette().action
                                    } else {
                                        palette().muted
                                    },
                                )
                            }))
                            .child(
                                text(move || message(label))
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || {
                                        rgb(if active() {
                                            palette().text
                                        } else {
                                            palette().muted
                                        })
                                    }),
                            ),
                    )
                    .into_element()
            })
            .collect::<Vec<_>>();
        let list = view().gap(px(4.)).child(entries);
        let rail = scroll()
            .flex_shrink_0()
            .bg(|| rgb(palette().daw_panel))
            .border_color(|| rgb(palette().border));
        if horizontal {
            rail.horizontal()
                .h(px(48.))
                .border_b_1()
                .child(list.flex_row().px(px(12.)).py(px(8.)))
        } else {
            rail.w(move || px(if window().width.0 < 900. { 148. } else { 176. }))
                .border_r_1()
                .child(list.px(px(10.)).py(px(20.)))
        }
    })
}

fn pages(page: Signal<Page>) -> impl IntoElement {
    let category = computed(move || info(page.get()).1);
    dynamic(move || {
        let i = category.get();
        let mut pages = PAGES
            .into_iter()
            .filter(|(_, parent, _, _)| *parent == i)
            .peekable();
        let first = pages.next()?;
        if pages.peek().is_none() {
            return Some(title(move || message(first.2)).into_element());
        }
        let tabs = std::iter::once(first)
            .chain(pages)
            .map(|(id, _, label, hint)| {
                let selected = move || page.get() == id;
                button()
                    .min_h(px(36.))
                    .px(px(12.))
                    .items_center()
                    .justify_center()
                    .border_b(px(2.))
                    .border_color(move || {
                        rgb(if selected() {
                            palette().action
                        } else {
                            palette().daw_canvas
                        })
                    })
                    .app_class("focus-visible:outline-2 hover:opacity-80 active:opacity-70")
                    .accessibility_label(message(label))
                    .selected(selected)
                    .when(!hint.is_empty(), |b| {
                        b.tooltip(text(move || message(hint)).into_element())
                    })
                    .on_press(move || page.set(id))
                    .child(
                        text(move || message(label))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || {
                                rgb(if selected() {
                                    palette().text
                                } else {
                                    palette().muted
                                })
                            }),
                    )
                    .into_element()
            })
            .collect::<Vec<_>>();
        Some(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(title(move || message(CATEGORIES[i].0)).flex_1())
                .child(view().flex_row().flex_wrap().gap(px(4.)).child(tabs))
                .into_element(),
        )
    })
}

pub(super) fn title(label: impl Fn() -> String + 'static) -> nsh_core::element::Text {
    text(label)
        .text_size(px(18.))
        .font_weight(FontWeight::BOLD)
        .text_color(|| rgb(palette().text))
}

pub(super) fn body(heading: impl IntoElement, content: impl IntoElement) -> impl IntoElement {
    let column = || {
        view()
            .w_full()
            .max_w(px(912.))
            .self_center()
            .style_with(|s| s.px(px(if window().width.0 < 900. { 20. } else { 32. })))
    };
    view()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .child(
            column()
                .flex_shrink_0()
                .pt(px(20.))
                .pb(px(12.))
                .child(heading),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.))
                .child(column().pb(px(32.)).child(content)),
        )
}

pub(crate) fn form_row(
    title: &'static str,
    hint: &'static str,
    content: impl IntoElement,
) -> impl IntoElement {
    let wide = || window().width.0 >= 736.;
    view()
        .mt(px(16.))
        .pt(px(16.))
        .border_t_1()
        .border_color(|| rgb(palette().border))
        .style_with(move |s| {
            if wide() {
                s.flex_row().gap(px(28.))
            } else {
                s.gap(px(12.))
            }
        })
        .child(
            view()
                .gap(px(5.))
                .style_with(move |s| {
                    if wide() {
                        s.w(px(if window().width.0 < 900. { 184. } else { 224. }))
                            .flex_shrink_0()
                    } else {
                        s
                    }
                })
                .child(
                    text(move || message(title))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(welcome::copy(hint, 12.).line_height(px(17.))),
        )
        .child(
            view()
                .min_w(px(0.))
                .style_with(move |s| if wide() { s.flex_1() } else { s })
                .child(content),
        )
}

pub(super) fn header(
    label: &'static str,
    tab: Signal<Tab>,
    actions: impl IntoElement,
) -> impl IntoElement {
    view()
        .min_h(px(56.))
        .py(px(10.))
        .flex_shrink_0()
        .px(px(16.))
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .bg(|| rgb(palette().surface))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .child(
            button()
                .w(px(32.))
                .h(px(32.))
                .rounded(px(6.))
                .bg(|| rgb(palette().raised))
                .border_1()
                .border_color(|| rgb(palette().border))
                .items_center()
                .justify_center()
                .app_class("focus-visible:outline-2 hover:opacity-80 active:opacity-70")
                .accessibility_label(message("Back"))
                .on_press(move || tab.set(Tab::Arrange))
                .child(dynamic(|| glyph(Icon::ArrowLeft, 16., palette().text))),
        )
        .child(
            text(move || message(label))
                .flex_1()
                .min_w(px(120.))
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD),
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
    let content = view()
        .gap(px(12.))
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
                        .child(dialog::secondary("Cancel", move || tab.set(Tab::Arrange)))
                        .child(
                            dialog::primary("Apply audio", move || apply.update(|v| *v += 1))
                                .disabled(move || !can_apply.get() || (live.get() && !ready.get())),
                        )
                        .into_element()
                } else if matches!(
                    page.get(),
                    Page::Engine
                        | Page::Recording
                        | Page::Shortcuts
                        | Page::MidiInput
                        | Page::MidiControls
                ) {
                    // Applying changes on these pages is a separate action.
                    dialog::secondary("Close", move || tab.set(Tab::Arrange)).into_element()
                } else {
                    dialog::primary("Done", move || tab.set(Tab::Arrange)).into_element()
                }
            }),
        ))
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .style_with(|s| {
                    if window().width.0 < 680. {
                        s
                    } else {
                        s.flex_row()
                    }
                })
                .child(categories(page))
                .child(body(pages(page), content)),
        )
}
