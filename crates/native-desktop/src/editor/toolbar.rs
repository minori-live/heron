use super::{Editor, PluginEditorMode as Mode};
use crate::i18n::message;
use heron_dsp_runtime::protocol::{
    PluginEditorAction as Action, PluginEditorCompareSlot as Compare,
    PluginEditorToolbarState as State,
};
use heron_native_ui::{motion, palette};
use nsh_base::button;
use nsh_core::{element::desktop, prelude::*};
use std::rc::Rc;

const STEPS: [u16; 10] = [50, 75, 100, 125, 150, 175, 200, 250, 300, 400];
const WRAPPED_HEIGHT: f32 = 96.;

pub(super) fn height(width: f32) -> f32 {
    if width < 520. { WRAPPED_HEIGHT } else { 60. }
}

fn key(
    label: &'static str,
    caption: String,
    enabled: bool,
    selected: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    button()
        .min_w(px(24.))
        .h(px(24.))
        .px(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if selected { p.action } else { p.border }))
        .items_center()
        .justify_center()
        .accessibility_label(message(label))
        .selected(selected)
        .disabled(!enabled)
        .style_with(move |s| {
            if enabled {
                s.cursor_pointer()
            } else {
                s.opacity(0.4)
            }
        })
        .style_with(motion::fast)
        .bg(rgb(if selected { p.action } else { p.raised }))
        .hover(move |s| {
            if enabled && !selected {
                s.bg(rgb(p.hover))
            } else {
                s
            }
        })
        .active(|s| s.opacity(0.8))
        .app_class("focus-visible:outline-2")
        .on_press(press)
        .child(
            text(caption)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if selected { p.inverse } else { p.text })),
        )
}

fn commands(editor: Rc<Editor>, state: State, narrow: bool) -> impl IntoElement {
    let group = || view().flex_row().items_center().gap(px(4.));
    let control = |label, enabled, selected, action: Action| {
        let e = editor.clone();
        key(label, message(label), enabled, selected, move || {
            e.apply(action.clone())
        })
    };
    let editing = group()
        .child(control(
            "A",
            state.can_compare,
            state.compare_slot == Compare::A,
            Action::Compare { slot: Compare::A },
        ))
        .child(control(
            "B",
            state.can_compare,
            state.compare_slot == Compare::B,
            Action::Compare { slot: Compare::B },
        ))
        .child(control("Copy", true, false, Action::Copy))
        .child(control("Paste", state.can_paste, false, Action::Paste))
        .child(control("Undo", state.can_undo, false, Action::Undo))
        .child(control("Redo", state.can_redo, false, Action::Redo));
    let native = state.active_mode == Mode::Native;
    let zoom = state.zoom_percent;
    let step = |label, display: &str, percent: Option<u16>| {
        let e = editor.clone();
        key(
            label,
            display.into(),
            native && percent.is_some(),
            false,
            move || {
                if let Some(zoom_percent) = percent {
                    e.apply(Action::Zoom { zoom_percent });
                }
            },
        )
    };
    // A plug-in view has its own native stacking order. Inline controls
    // remain operable even when a popover would sit underneath that view.
    let settings = group()
        .child(control(
            "Editor",
            true,
            native,
            Action::Mode { mode: Mode::Native },
        ))
        .child(control(
            "Parameters",
            true,
            !native,
            Action::Mode {
                mode: Mode::Parameters,
            },
        ))
        .child(step(
            "Zoom out",
            "−",
            STEPS.into_iter().rev().find(|v| *v < zoom),
        ))
        .child(step("Reset zoom", &format!("{zoom}%"), Some(100)))
        .child(step("Zoom in", "+", STEPS.into_iter().find(|v| *v > zoom)));
    view()
        .style_with(move |s| {
            if narrow {
                s.gap(px(7.))
            } else {
                s.flex_row().justify_between()
            }
        })
        .child(editing)
        .child(settings)
}

fn sidechain(studio: std::rc::Weak<crate::studio::Session>, id: String) -> impl IntoElement {
    let opened = signal(false);
    let label = message("Side-chain");
    let parent = desktop::current_window().id().to_owned();
    view()
        .child(key("Side-chain", label.clone(), true, false, move || {
            opened.set(true)
        }))
        .child(when(
            move || opened.get(),
            move || {
                let studio = studio.clone();
                let id = id.clone();
                desktop::window()
                    .id("editor-routing")
                    .kind(nsh_core::desktop::WindowKind::Dialog)
                    .parent(parent.clone())
                    .title(label.clone())
                    .default_size(size(px(380.), px(280.)))
                    .on_open_change(move |e| opened.set(e.open))
                    .content(move || {
                        super::window::fit_dialog();
                        view()
                            .flex_1()
                            .p_4()
                            .bg(|| rgb(palette().surface))
                            .text_color(|| rgb(palette().text))
                            .child(studio.upgrade().and_then(|s| s.editor_routing(&id)))
                    })
            },
        ))
}

pub(super) fn bar(
    editor: Rc<Editor>,
    studio: std::rc::Weak<crate::studio::Session>,
    id: String,
) -> impl IntoElement {
    let window = desktop::current_window();
    let bar = window.clone();
    let bar_height = computed(move || {
        let frame = window.state();
        height(frame.map_or(640., |s| s.content_bounds.size.width.0))
    });
    let name = editor.name;
    let error = editor.error;
    view()
        .flex_shrink_0()
        .h(move || px(bar_height.get()))
        .bg(|| rgb(palette().surface))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .gap(px(2.))
        .child(
            view()
                .flex_row()
                .h(px(30.))
                .style_with(move |s| {
                    let edge = bar.title_bar();
                    s.pl(px(edge.left.0.max(9.))).pr(px(edge.right.0))
                })
                .items_center()
                .gap(px(7.))
                .child(
                    view()
                        .w(px(4.))
                        .h(px(16.))
                        .rounded(px(2.))
                        .bg(|| rgb(palette().action)),
                )
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .min_w(px(0.))
                        .justify_center()
                        .window_drag(true)
                        .child(
                            text(move || {
                                let warning = error.get();
                                if warning.is_empty() {
                                    name.get()
                                } else {
                                    warning
                                }
                            })
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || {
                                rgb(if error.get().is_empty() {
                                    palette().text
                                } else {
                                    palette().danger
                                })
                            }),
                        ),
                )
                .child(
                    studio
                        .upgrade()
                        .is_some_and(|s| s.has_editor_routing(&id))
                        .then(|| sidechain(studio, id)),
                )
                .child(crate::app::window_controls()),
        )
        .child(dynamic(move || {
            let state = editor.toolbar.get()?;
            Some(view().px(px(9.)).child(commands(
                editor.clone(),
                state,
                bar_height.get() == WRAPPED_HEIGHT,
            )))
        }))
}
