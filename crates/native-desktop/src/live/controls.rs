use super::{Session, capture, hierarchy, mixer, worker::State};
use crate::{
    app::{action, dialog},
    i18n::message,
};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_base::button;
use nsh_core::prelude::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sheet {
    Devices,
    Midi,
    Insert,
    Parameters,
    Fields,
    RemoveChannel,
    Routing,
    Capture,
    Leave,
    Switch,
    Layer(hierarchy::Action),
}

#[derive(Clone, Copy)]
pub(super) struct Workspace {
    pub left: Signal<bool>,
    pub right: Signal<bool>,
    pub channel: Signal<String>,
    pub sheet: Signal<Option<Sheet>>,
    pub device_draft: Signal<Option<super::hardware::Draft>>,
    pub selected: Signal<String>,
    pub switch_to: Signal<String>,
    pub mixer_width: Signal<f32>,
    pub viewport: Signal<f32>,
}

impl Workspace {
    pub fn new(right: Signal<bool>) -> Self {
        Self {
            switch_to: signal(String::new()),
            left: signal(true),
            right,
            sheet: signal(None),
            device_draft: signal(None),
            channel: signal("audio-1".into()),
            selected: signal("project".into()),
            mixer_width: signal(520.),
            viewport: signal(1120.),
        }
    }
}

fn control_group() -> nsh_core::element::View {
    view()
        .p(move || px(if window().width.0 <= 1279. { 1. } else { 2. }))
        .border_1()
        .border_color(rgba(0))
        .gap(px(1.))
        .flex_row()
        .rounded(px(10.))
        .bg(rgba(if dark() { 0xffffff0f } else { 0x1b1d230d }))
}
pub(super) fn pill(
    name: String,
    disabled: bool,
    primary: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let p = palette();
    button()
        .min_h(px(24.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(if primary {
            rgba(0)
        } else {
            rgba(if dark() { 0xffffff14 } else { 0x1b1d2314 })
        })
        .app_class("hover:opacity-85 active:opacity-75 disabled:opacity-45 focus-visible:outline-2")
        .items_center()
        .justify_center()
        .bg(if primary {
            rgb(p.emphasis)
        } else {
            rgba(if dark() { 0xffffff0f } else { 0x1b1d230d })
        })
        .disabled(disabled)
        .accessibility_label(name.clone())
        .on_press(press)
        .child(
            text(name)
                .text_size(px(12.))
                .line_height(px(14.4))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if primary { p.emphasis_text } else { p.text })),
        )
}
pub(super) fn tool(
    label: &'static str,
    icon: Icon,
    active: bool,
    cb: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    button()
        .w(px(26.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(rgba(if active { (p.action << 8) | 0x33 } else { 0 }))
        .app_class("hover:bg-neutral-500/15 focus-visible:outline-2")
        .accessibility_label(message(label))
        .tooltip(heron_native_ui::feedback::tip(text(message(label))))
        .on_press(cb)
        .child(glyph(icon, 16., if active { p.action } else { p.subtle }))
}

pub(super) fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .gap(px(8.))
        .child(
            text(message(label))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(control)
}

pub(super) fn check(
    label: String,
    description: String,
    checked: impl Fn() -> bool + 'static,
    update: impl Fn(bool) + 'static,
) -> impl IntoElement {
    let selected = computed(checked);
    let p = palette();
    nsh_base::checkbox()
        .checked(move || selected.get())
        .on_change(move |value: &bool| update(*value))
        .accessibility_label(label.clone())
        .flex_row()
        .items_start()
        .gap(px(10.))
        .indicator_style(move |s| {
            s.size(px(18.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(p.strong))
                .items_center()
                .justify_center()
        })
        .indicator(
            text(move || if selected.get() { "✓" } else { "" })
                .text_size(px(13.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(p.action)),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(
                    text(label)
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(description)
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(rgb(p.muted)),
                ),
        )
}

pub(super) fn entry(
    label: &'static str,
    value: Signal<String>,
    w: Workspace,
) -> nsh_core::element::Input {
    let p = palette();
    nsh_core::element::input()
        .label(message(label))
        .value(value)
        .on_change(move |v: &str| value.set(v.to_owned()))
        // NSH gives Escape to the focused text input before modal navigation.
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                w.sheet.set(None);
            }
        })
        .w_full()
        .h(px(40.))
        .px(px(12.))
        .rounded(px(10.))
        .bg(rgb(p.sunken))
        .border_1()
        .border_color(rgb(p.border))
        .app_class(format!("focus:border-[#{:06x}]", p.action))
        .caret_color(rgb(p.action))
        .text_size(px(9.))
        .text_color(rgb(p.text))
}

pub(super) fn document(s: Rc<Session>, state: State, w: Workspace) -> impl IntoElement {
    let p = palette();
    let current_layer = state
        .layers
        .iter()
        .find(|l| l.id == state.layer)
        .map(super::labels::layer)
        .unwrap_or_default();
    let name = &state.rig.config.name;
    let title = if name == "Untitled" {
        message("Untitled Live")
    } else {
        name.clone()
    };
    let busy = s.busy;
    let toggle = s.clone();
    let running = state.running;
    let mut bar = view()
        .h(px(56.))
        .w_full()
        .flex_row()
        .items_center()
        .style_with(move |v| v.px(px(if w.viewport.get() <= 1279. { 8. } else { 12. })))
        .gap(px(12.))
        .border_b_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.surface))
        .child(dynamic(move || {
            control_group().child(tool(
                "Live document",
                Icon::PanelLeft,
                w.left.get(),
                move || w.left.update(|v| *v = !*v),
            ))
        }))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .min_w(px(0.))
                .child(
                    button()
                        .min_w(px(0.))
                        .flex_shrink(1.)
                        .disabled(move || running || busy.get())
                        .accessibility_label(message("Show name"))
                        .tooltip(heron_native_ui::feedback::tip(text(message("Rename"))))
                        .on_press(move || {
                            w.sheet
                                .set(Some(Sheet::Layer(hierarchy::Action::RenameShow)))
                        })
                        .child(
                            text(title)
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
                .child(state.dirty.then(|| text("•").text_color(rgb(p.muted))))
                .child(
                    text(format!(
                        "{} · {current_layer}",
                        message(if running { "Perform" } else { "Edit" })
                    ))
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .truncate(),
                ),
        );
    if !running && s.owns_device.get() {
        let recover = s.clone();
        bar = bar.child(action("Stop audio", move || {
            recover.run(|s| async move { s.stop(true).await })
        }));
    } else if running {
        let preview = s.clone();
        bar = bar
            .child(
                pill(
                    if state.pending == 0 {
                        message("Capture…")
                    } else {
                        format!("{} · {}", message("Capture…"), state.pending)
                    },
                    false,
                    false,
                    move || {
                        preview.run(move |s| async move {
                            s.capture_editor().await?;
                            s.worker()?.with(|d| d.preview()).await?;
                            w.sheet.set(Some(Sheet::Capture));
                            Ok(())
                        })
                    },
                )
                .disabled(move || busy.get()),
            )
            .child(
                pill(message("Return to Edit"), false, false, move || {
                    toggle.run(move |s| async move {
                        s.finish_editor().await?;
                        if s.current()?.pending > 0 {
                            w.sheet.set(Some(Sheet::Leave));
                            Ok(())
                        } else {
                            s.stop(false).await
                        }
                    });
                })
                .disabled(move || busy.get()),
            );
    } else {
        bar = bar.child(
            pill(message("Start Perform"), false, true, move || {
                let layer = String::from("project");
                w.selected.set(layer.clone());
                toggle.run(move |s| async move { s.activate(layer).await })
            })
            .disabled(move || busy.get()),
        );
    }
    bar = bar
        .child(
            control_group()
                .child(
                    view()
                        .disabled(move || running || busy.get())
                        .style_with(move |v| if running { v.opacity(0.32) } else { v })
                        .child(tool(
                            "Audio & MIDI devices",
                            Icon::Settings2,
                            false,
                            move || w.sheet.set(Some(Sheet::Devices)),
                        )),
                )
                .child(dynamic(move || {
                    tool("Mixer", Icon::SlidersHorizontal, w.right.get(), move || {
                        w.right.update(|v| *v = !*v)
                    })
                })),
        )
        .child(mixer::master(s.clone(), &state, w.viewport));
    let tree = hierarchy::panel(s.clone(), &state, w);
    let mixer_session = s.clone();
    let mixer_state = state.clone();
    let body = view()
        .flex_row()
        .h_full()
        .w_full()
        .child(
            view()
                .style_with(move |v| {
                    if w.left.get() {
                        v.w(px(if w.viewport.get() <= 1100. {
                            184.
                        } else {
                            214.
                        }))
                        .flex_shrink_0()
                    } else {
                        v.hidden()
                    }
                })
                .child(tree),
        )
        .child(view().flex_1().min_w(px(0.)).bg(rgb(p.workspace)))
        .child(when(
            move || w.right.get(),
            move || {
                view()
                    .w(move || px(visible_width(w.mixer_width.get(), w.viewport.get())))
                    .h_full()
                    .flex_shrink_0()
                    .border_l_1()
                    .border_color(rgb(p.border))
                    .child(mixer::panel(mixer_session.clone(), &mixer_state, w))
                    .child(mixer_separator(w.mixer_width, w.viewport))
            },
        ));
    let popup = s.clone();
    view()
        .on_layout(move |b: &Bounds<Points>| {
            if w.viewport.get_untracked() != b.size.width.0 {
                w.viewport.set(b.size.width.0);
            }
        })
        .w_full()
        .h_full()
        .bg(rgb(p.canvas))
        .text_color(rgb(p.text))
        .child(bar)
        .child(view().flex_1().overflow_hidden().child(body))
        .child(super::health::panel(s.clone()))
        .child(dynamic(move || {
            let sheet = w.sheet.get()?;
            let heading = match sheet {
                Sheet::Devices => "Audio & MIDI devices",
                Sheet::Midi => "MIDI control mappings",
                Sheet::Insert => "Plug-in rack",
                Sheet::Parameters => "Plug-in parameters",
                Sheet::Fields => "Field overrides…",
                Sheet::RemoveChannel => "Delete channel",
                Sheet::Routing => "Routing",
                Sheet::Capture => "Capture Performance Changes",
                Sheet::Leave | Sheet::Switch => "Keep performance changes?",
                Sheet::Layer(a) => a.title(),
            };
            let close = popup.clone();
            let dismiss = move || {
                let parent = (sheet == Sheet::Midi).then(|| {
                    if w.device_draft.with_untracked(Option::is_some) {
                        Sheet::Devices
                    } else {
                        Sheet::Routing
                    }
                });
                w.sheet.set(parent);
                if close.midi_learn.get_untracked().is_some() {
                    close.run(|s| async move {
                        super::midi::configure(&s.audio, &[]).await?;
                        s.midi_learn.set(None);
                        Ok(())
                    });
                }
            };
            let inner = match sheet {
                Sheet::Devices => super::hardware::choices(popup.clone(), w).into_element(),
                Sheet::Midi => view()
                    .gap(px(12.))
                    .child(super::midi::panel(popup.clone(), &state))
                    .child(dialog::actions().child(dialog::secondary("Done", dismiss.clone())))
                    .into_element(),
                Sheet::Insert => {
                    super::slots::rack(popup.clone(), &state, w.channel.get_untracked())
                        .into_element()
                }
                Sheet::Parameters => super::parameters::panel(popup.clone(), &state).into_element(),
                Sheet::Fields => hierarchy::fields(popup.clone(), &state, w, true).into_element(),
                Sheet::RemoveChannel => mixer::remove(popup.clone(), &state, w).into_element(),
                Sheet::Routing => mixer::routes(popup.clone(), &state, w).into_element(),
                Sheet::Capture => capture::sheet(popup.clone(), &state, w).into_element(),
                Sheet::Leave | Sheet::Switch => {
                    capture::leave(popup.clone(), w, sheet == Sheet::Switch).into_element()
                }
                Sheet::Layer(kind) => {
                    hierarchy::edit_form(popup.clone(), &state, w, kind).into_element()
                }
            };
            let width = match sheet {
                Sheet::Fields | Sheet::Capture => 896.,
                Sheet::Leave | Sheet::Switch | Sheet::RemoveChannel => 448.,
                _ => 608.,
            };
            let busy = popup.busy;
            let status = popup.status;
            let content = view()
                .gap(px(10.))
                .disabled(move || busy.get())
                .child(inner)
                .child(when(
                    move || !status.with(String::is_empty),
                    move || {
                        text(move || status.get())
                            .text_size(px(12.))
                            .text_color(|| rgb(palette().warning))
                            .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                    },
                ));
            let description = match sheet {
                Sheet::Fields => message("Edits change the defining layer shown below. Create an override to limit later edits to {name}; Set edits affect its inheriting Patches.")
                    .replace("{name}", &state.layers.iter().find(|l| l.id == state.layer).map(super::labels::layer).unwrap_or_default()),
                Sheet::Capture => message("Scalar selections update their defining layers. Choose where each complete plug-in state is saved. This frozen preview commits in one undoable change; later adjustments remain in the performance."),
                Sheet::Leave | Sheet::Switch => message("Some adjustments have not been captured. Choose values to keep, or discard them before changing the active sound or returning to Edit."),
                _ => String::new(),
            };
            Some(dialog::form(
                dialog::Header {title: move || message(heading), category:"",description},
                width,
                move || busy.get(),
                dismiss,
                content,
                None,
            ))
        }))
}

fn maximum_width(viewport: f32) -> f32 {
    (viewport - 414.).max(360.)
}
fn visible_width(preferred: f32, viewport: f32) -> f32 {
    preferred.clamp(360., maximum_width(viewport))
}
fn mixer_separator(width: Signal<f32>, viewport: Signal<f32>) -> impl IntoElement {
    let start = signal(None::<(f32, f32)>);
    let change = move |value: f32| width.set(visible_width(value, viewport.get_untracked()));
    let click = signal((f64::NEG_INFINITY, 0f32));
    let cancel = move || {
        if let Some((n, _)) = start.get_untracked() {
            width.set(n);
            start.set(None);
        }
    };
    view()
        .absolute()
        .left(px(-3.))
        .top(px(0.))
        .w(px(6.))
        .h_full()
        .items_center()
        .bg(rgba(0))
        .accessible(true)
        .role(AccessibilityRole::Adjustable)
        .label(message("Resize Mixer"))
        .accessibility_value(move || {
            Some(nsh_core::AccessibilityValue {
                min: Some(360.),
                max: Some(maximum_width(viewport.get())),
                now: Some(visible_width(width.get(), viewport.get())),
                text: None,
            })
        })
        .focusable(true)
        .on_press(|| {})
        .claim_touches(TouchClaim::on_start().ask(|r: &ClaimRequest| r.claim()))
        .keep_touches(true)
        .on_responder_grant(move |e: &ResponderEvent| {
            start.set(Some((width.get_untracked(), e.page.x.0)))
        })
        .on_responder_move(move |e: &ResponderEvent| {
            if let Some((n, x)) = start.get_untracked() {
                change(visible_width(n, viewport.get_untracked()) + x - e.page.x.0);
            }
        })
        .on_responder_release(move |e: &ResponderEvent| {
            if e.gesture.delta.x.0.abs() < 3. {
                let (previous, x) = click.get_untracked();
                if (0. ..=400.).contains(&(e.timestamp - previous)) && (e.page.x.0 - x).abs() < 4. {
                    change(520.);
                    click.set((f64::NEG_INFINITY, 0.));
                } else {
                    click.set((e.timestamp, e.page.x.0));
                }
            }
            start.set(None)
        })
        .on_responder_terminate(move |_: &ResponderEvent| cancel())
        .on_key_down(move |e: &KeyEvent| match e.key.as_ref() {
            "ArrowLeft" => {
                change(visible_width(width.get_untracked(), viewport.get_untracked()) + 10.)
            }
            "ArrowRight" => {
                change(visible_width(width.get_untracked(), viewport.get_untracked()) - 10.)
            }
            "Home" => change(520.),
            "Escape" => cancel(),
            _ => (),
        })
}
