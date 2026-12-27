//! Shared vertical channel strips for Studio and Live.
use crate::palette;
use nsh_base::button;
use nsh_core::prelude::*;
use std::{cell::Cell, rc::Rc};

mod popups;
pub use popups::search_query;
pub use popups::{close_popup, menu_action, menu_button, menu_slot, picker_popup, popup};
mod faces;
mod insert;
pub use faces::{
    add_channel_button, channel_color, channel_menu, empty_instrument, empty_slot, format_toggle,
    history_button, input_button, input_capsule, mixer_title, send_row, send_target,
};
pub use insert::{Insert, insert};
pub fn trash_icon(ink: u32, size: f32) -> impl IntoElement {
    faces::line_icon(
        "M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7M14 10v7",
        ink,
        size,
    )
}
mod meter;
pub(crate) fn master_meter(meter: impl Fn() -> f32 + 'static) -> impl Fn() -> f32 {
    let (reading, _) = meter::display(move || {
        let n = meter();
        (n, n, false)
    });
    move || reading.with(|r| 10f32.powf(r.bars[0] / 20.))
}
mod parameter;
pub use meter::meter_preferences;
pub use parameter::{compact_pan, fader, pan, send_level};

#[derive(Clone, Copy)]
pub struct Layout {
    pub inserts: usize,
    pub sends: usize,
}
pub struct Strip {
    pub name: String,
    pub kind: String,
    pub background: u32,
    pub color: u32,
    pub selected: bool,
    pub input: AnyElement,
    pub inserts: AnyElement,
    pub sends: AnyElement,
    pub output: AnyElement,
    pub pan: AnyElement,
    pub fader: AnyElement,
    pub controls: AnyElement,
    pub select: Rc<dyn Fn()>,
}

const WIDTH: f32 = 112.;
const INPUT: f32 = 52.;
const OUTPUT: f32 = 44.;
const STATUS: f32 = 34.;
const PAN: f32 = 78.;
const FADER: f32 = 222.;
const CONTROLS: f32 = 60.;
const NAME: f32 = 40.;
impl Layout {
    fn inserts(self) -> f32 {
        12. + self.inserts.max(1) as f32 * 24.
    }
    fn sends(self) -> f32 {
        12. + self.sends.max(1) as f32 * 26.
    }
}
fn local(english: &'static str, chinese: &'static str) -> &'static str {
    if locale().as_str().starts_with("zh") {
        chinese
    } else {
        english
    }
}
fn tint(base: u32, tint: u32, percent: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |value, shift| {
        value
            | (((((base >> shift) & 255) * (100 - percent) + ((tint >> shift) & 255) * percent)
                / 100)
                << shift)
    })
}
fn cell(body: impl IntoElement, height: f32) -> impl IntoElement {
    view()
        .h(px(height))
        .flex_shrink_0()
        .justify_center()
        .overflow_hidden()
        .px(px(6.))
        .border_b_1()
        .border_color(rgb(palette().mix_divider))
        .child(body)
}
pub fn indicator(label: String) -> impl IntoElement {
    let p = palette();
    view()
        .h(px(25.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.face_empty))
        .items_center()
        .justify_center()
        .child(
            text(label.to_uppercase())
                .text_size(px(8.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.faint)),
        )
}
pub fn strip_with_menu(
    channel: Strip,
    layout: Layout,
    menu: Option<AnyElement>,
) -> impl IntoElement {
    build(channel, layout, menu, None)
}
pub fn strip_with_name(
    channel: Strip,
    layout: Layout,
    menu: Option<AnyElement>,
    rename: Rc<dyn Fn(String)>,
) -> impl IntoElement {
    build(channel, layout, menu, Some(rename))
}
fn build(
    channel: Strip,
    layout: Layout,
    menu: Option<AnyElement>,
    rename: Option<Rc<dyn Fn(String)>>,
) -> impl IntoElement {
    let p = palette();
    let color = channel.color;
    let name = channel.name;
    let select = channel.select;
    let kind = channel.kind;
    let shade = if channel.selected {
        p.mix_selected
    } else {
        channel.background
    };
    view()
        .w(px(WIDTH))
        .flex_shrink_0()
        .rounded(px(5.))
        .overflow_hidden()
        .bg(rgb(shade))
        .border_r_1()
        .border_color(rgb(p.border))
        .border_l_1()
        .border_l_color(rgb(if channel.selected { color } else { p.mix_edge }))
        .child(view().h(px(2.)).bg(rgb(if channel.selected {
            color
        } else {
            tint(shade, color, 60)
        })))
        .child(channel.selected.then(|| {
            view()
                .absolute()
                .top(px(0.))
                .bottom(px(0.))
                .left(px(0.))
                .w(px(2.))
                .bg(rgb(color))
                .pointer_events(PointerEvents::None)
        }))
        .child(cell(channel.input, INPUT))
        .child(rack(channel.inserts, layout.inserts()))
        .child(rack(channel.sends, layout.sends()))
        .child(cell(channel.output, OUTPUT))
        .child(cell(
            faces::inactive(local("No Group", "无编组").into(), shade, p.muted),
            STATUS,
        ))
        .child(cell(
            faces::inactive(local("Read", "读取").into(), shade, p.mix_automation),
            STATUS,
        ))
        .child(cell(channel.pan, PAN))
        .child(cell(channel.fader, FADER))
        .child(cell(channel.controls, CONTROLS))
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(NAME))
                .bg(rgb(tint(p.surface, color, 14)))
                .px(px(3.))
                .child(view().w(px(3.)).h(px(26.)).bg(rgb(color)))
                .child(name_editor(name, kind, color, select, rename))
                .child(menu),
        )
}

// Start every channel's first slot on the same row, including master and
// channels with fewer processors than their neighbours.
fn rack(body: AnyElement, height: f32) -> impl IntoElement {
    view()
        .h(px(height))
        .px(px(6.))
        .pt(px(6.))
        .flex_shrink_0()
        .overflow_hidden()
        .border_b_1()
        .border_color(rgb(palette().mix_divider))
        .child(body)
}

// Enter and focus loss share the same commit, including when pressing
// Enter causes a subsequent blur. Escape closes without saving the draft.
pub fn inline_editor(
    value: String,
    editing: Signal<bool>,
    commit: impl Fn(&str) + 'static,
) -> nsh_core::element::Input {
    let draft = signal(value.clone());
    let accept = Rc::new(move |raw: &str| {
        if editing.get_untracked() {
            editing.set(false);
            let raw = raw.trim();
            if !raw.is_empty() && raw != value {
                commit(raw)
            }
        }
    });
    let enter = accept.clone();
    let p = palette();
    nsh_core::element::input()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(p.focus))
        .bg(rgb(p.data_control))
        .text_color(rgb(p.text))
        .text_size(px(10.))
        .px(px(3.))
        .value(move || draft.get())
        .auto_focus(true)
        .select_text_on_focus(true)
        .on_change(move |raw: &str| draft.set(raw.to_owned()))
        .on_submit(move |raw: &str| enter(raw))
        .on_blur(move || accept(&draft.get_untracked()))
        .on_key_down(move |event: &KeyEvent| {
            if event.key.as_ref() == "Escape" {
                editing.set(false)
            }
        })
}

fn name_editor(
    name: String,
    kind: String,
    color: u32,
    select: Rc<dyn Fn()>,
    rename: Option<Rc<dyn Fn(String)>>,
) -> impl IntoElement {
    let p = palette();
    let editing = signal(false);
    dynamic(move || {
        if editing.get()
            && let Some(rename) = rename.clone()
        {
            inline_editor(name.clone(), editing, move |name| rename(name.into()))
                .flex_1()
                .h(px(27.))
                .into_element()
        } else {
            let select = select.clone();
            let editable = rename.is_some();
            view()
                .flex_1()
                .h(px(NAME))
                .justify_center()
                .items_center()
                .bg(rgb(tint(p.surface, color, 14)))
                .focusable(true)
                .cursor_pointer()
                .style_with(crate::motion::fast)
                .hover(move |s| s.bg(rgb(tint(p.hover, color, 20))))
                .focus_visible(move |s| s.bg(rgb(tint(p.hover, color, 26))))
                .accessible(true)
                .role(AccessibilityRole::Button)
                .label(format!("{name} · {kind}"))
                .on_press(move |event: &PressEvent| {
                    if editable && event.clicks >= 2 {
                        editing.set(true)
                    } else {
                        select()
                    }
                })
                .on_key_down(move |event: &KeyEvent| {
                    if editable && event.key.as_ref() == "F2" {
                        editing.set(true)
                    }
                })
                .child(
                    text(name.clone())
                        .w_full()
                        .truncate()
                        .text_center()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text)),
                )
                .into_element()
        }
    })
}

#[derive(Clone, Default)]
pub struct ScrollPosition(Rc<Cell<f32>>, Rc<Cell<f32>>);
pub fn console_at(
    layout: Layout,
    strips: Vec<AnyElement>,
    labels: [String; 8],
    position: ScrollPosition,
) -> impl IntoElement {
    let p = palette();
    let [input, fx, send, output, pan, vol, controls, name] = labels;
    let rows = [
        (input, INPUT),
        (fx, layout.inserts()),
        (send, layout.sends()),
        (output, OUTPUT),
        (local("Group", "编组").into(), STATUS),
        (local("Automation", "自动化").into(), STATUS),
        (pan, PAN),
        (vol, FADER),
        (controls, CONTROLS),
        (name, NAME),
    ];
    let height = 2. + rows.iter().map(|(_, h)| h).sum::<f32>();
    let gutter = view()
        .flex_shrink_0()
        .w(px(67.))
        .bg(rgb(p.mix_section))
        .child(view().h(px(2.)))
        .child(
            rows.into_iter()
                .map(|(label, h)| {
                    cell(
                        view().items_end().child(
                            text(label.to_uppercase())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(7.5))
                                .text_color(rgb(p.muted)),
                        ),
                        h,
                    )
                    .into_element()
                })
                .collect::<Vec<_>>(),
        );
    let ScrollPosition(x, y) = position;
    scroll()
        .bg(rgb(p.mix_surface))
        .scrollbar(crate::vertical_scrollbar())
        .flex_1()
        .min_h(px(0.))
        .content_offset(point(px(0.), px(y.get())))
        .on_scroll(move |e: &ScrollEvent| y.set(e.offset.y.0))
        .child(
            view()
                .flex_row()
                .items_start()
                .h(px(height))
                .w_full()
                .pr(px(16.))
                .bg(rgb(p.mix_surface))
                .child(gutter)
                .child(
                    scroll()
                        .horizontal()
                        .h(px(height))
                        .flex_1()
                        .content_offset(point(px(x.get()), px(0.)))
                        .on_scroll(move |e: &ScrollEvent| x.set(e.offset.x.0))
                        .child(view().flex_row().child(strips)),
                ),
        )
}

pub fn slot(label: String, activate: impl Fn() + 'static) -> impl IntoElement {
    let p = palette();
    button()
        .min_w(px(0.))
        .items_center()
        .justify_center()
        .w_full()
        .h(px(22.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.sunken))
        .text_color(rgb(p.text))
        .cursor_pointer()
        .style_with(crate::motion::fast)
        .hover(move |s| s.bg(rgb(p.hover)).border_color(rgb(p.strong)))
        .active(|s| s.opacity(0.8))
        .focus_visible(move |s| s.border_color(rgb(p.focus)))
        .px(px(3.))
        .accessibility_label(label.clone())
        .on_press(activate)
        .child(text(label).text_size(px(9.)))
}
pub fn state_button(
    label: String,
    glyph: &'static str,
    active: bool,
    color: u32,
    activate: impl Fn() + 'static,
) -> impl IntoElement {
    state_face(label, glyph, active, color, false).on_press(activate)
}

pub fn track_state_button(
    label: String,
    glyph: &'static str,
    active: bool,
    color: u32,
) -> nsh_base::ButtonElement {
    state_face(label, glyph, active, color, true)
}

fn state_face(
    label: String,
    glyph: &'static str,
    active: bool,
    color: u32,
    track: bool,
) -> nsh_base::ButtonElement {
    let p = palette();
    let (width, height) = match glyph {
        _ if track => (17., 17.),
        "R" | "I" => (21., 19.),
        "M" | "S" => (34., 25.),
        "Bnc" => (34., 19.),
        _ => (23., 23.),
    };
    let tone = color << 8;
    let (bg, edge, ink) = match (active, glyph) {
        (true, "R") => (tone | 255, tone | 255, 0xffffff),
        (true, _) => (tone | 51, tone | 92, color),
        (false, _) => (
            p.raised << 8 | 255,
            p.border << 8 | 255,
            tint(p.muted, color, 78),
        ),
    };
    button()
        .w(px(width))
        .items_center()
        .justify_center()
        .h(px(height))
        .app_class(match glyph {
            _ if track => "rounded-[3px] disabled:opacity-75 disabled:cursor-default",
            "R" => "rounded-l",
            "I" => "rounded-r -ml-px",
            _ => "rounded",
        })
        .border_1()
        .border_color(rgba(edge))
        .bg(rgba(bg))
        .text_color(rgb(ink))
        .cursor_pointer()
        .style_with(crate::motion::fast)
        .hover(move |s| match (active, glyph) {
            (false, "Bnc" | "❄") => s
                .bg(rgba(tone | 51))
                .border_color(rgba(tone | 92))
                .text_color(rgb(color)),
            (false, _) => s.bg(rgb(p.hover)),
            _ => s,
        })
        .active(|s| s.opacity(0.8))
        .focus_visible(move |s| s.border_color(rgb(p.focus)))
        .accessibility_label(label.clone())
        .tooltip(crate::feedback::tip(text(label)))
        .selected(active)
        .child(
            text(glyph)
                .text_size(px(if track {
                    9.
                } else if height == 19. {
                    10.
                } else {
                    11.
                }))
                .font_weight(FontWeight::BOLD),
        )
}
