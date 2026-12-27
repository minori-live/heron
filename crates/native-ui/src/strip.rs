//! Shared vertical channel strips for Studio and Live.
use crate::palette;
use nsh_base::{MenuEvent, OpenChangeReason, SubmenuEvent, button, menu, menu_item, submenu};
use nsh_core::prelude::*;
use std::{cell::Cell, rc::Rc};

mod faces;
pub use faces::{
    add_channel_button, channel_color, channel_menu, empty_slot, format_toggle, history_button,
    input_button, input_capsule, mixer_title,
};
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
        .child(view().h(px(2.)).bg(rgb(tint(shade, color, 60))))
        .child(cell(channel.input, INPUT))
        .child(cell(channel.inserts, layout.inserts()))
        .child(cell(channel.sends, layout.sends()))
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

fn name_editor(
    name: String,
    kind: String,
    color: u32,
    select: Rc<dyn Fn()>,
    rename: Option<Rc<dyn Fn(String)>>,
) -> impl IntoElement {
    let p = palette();
    let editing = signal(false);
    let last = Rc::new(Cell::new(None::<std::time::Instant>));
    dynamic(move || {
        if editing.get()
            && let Some(rename) = rename.clone()
        {
            nsh_core::element::input()
                .flex_1()
                .h(px(27.))
                .value(name.clone())
                .auto_focus(true)
                .on_submit(move |name: &str| {
                    editing.set(false);
                    if !name.trim().is_empty() {
                        rename(name.trim().to_owned())
                    }
                })
                .on_blur(move || editing.set(false))
                .on_key_down(move |event: &KeyEvent| {
                    if event.key.as_ref() == "Escape" {
                        editing.set(false)
                    }
                })
                .into_element()
        } else {
            let select = select.clone();
            let last = last.clone();
            let editable = rename.is_some();
            view()
                .flex_1()
                .h(px(NAME))
                .justify_center()
                .items_center()
                .bg(rgb(tint(p.surface, color, 14)))
                .accessible(true)
                .role(AccessibilityRole::Button)
                .label(format!("{name} · {kind}"))
                .on_press(move || {
                    let now = std::time::Instant::now();
                    if editable
                        && last
                            .replace(Some(now))
                            .is_some_and(|t| now.duration_since(t).as_millis() <= 400)
                    {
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
    let p = palette();
    let (width, height) = match glyph {
        "R" | "I" => (20., 18.),
        "M" | "S" => (33., 24.),
        "Bnc" => (36., 24.),
        _ => (23., 23.),
    };
    button()
        .w(px(width))
        .items_center()
        .justify_center()
        .h(px(height))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(if active { color } else { p.sunken }))
        .text_color(rgb(if active { p.canvas } else { p.muted }))
        .accessibility_label(label)
        .selected(active)
        .on_press(activate)
        .child(text(glyph).text_size(px(9.)))
}
pub fn menu_slot(label: String, body: impl Fn() -> AnyElement + 'static) -> impl IntoElement {
    menu_button(label.clone(), label, None, body)
}
pub fn menu_button(
    label: String,
    value: String,
    color: Option<u32>,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    let p = palette();
    let submenu = use_context::<Popup>().is_some();
    // NSH attaches the menu's press, hover and key handlers to this node.
    let trigger = view()
        .focusable(true)
        .role(AccessibilityRole::Button)
        .h(px(if submenu { 28. } else { 25. }))
        .justify_center()
        .w_full()
        .bg(rgb(color.unwrap_or(if submenu {
            p.raised
        } else {
            p.face_neutral
        })))
        .rounded(px(4.))
        .px(px(if submenu { 10. } else { 4. }))
        .when(!submenu, |v| v.border_1().border_color(rgb(p.border)))
        .app_class(format!(
            "hover:bg-[#{:06x}] focus-visible:outline-2 aria-expanded:bg-[#{:06x}]",
            p.hover, p.hover
        ))
        .label(label)
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(value)
                        .min_w(px(0.))
                        .truncate()
                        .when(!submenu, |v| {
                            v.font_family("Cascadia Mono")
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .text_size(px(if submenu { 12. } else { 9. }))
                        .text_color(rgb(if color.is_some() { p.canvas } else { p.text })),
                )
                .child(
                    text(if submenu { "›" } else { "⌄" })
                        .text_size(px(if submenu { 15. } else { 9. }))
                        .text_color(rgb(if color.is_some() { p.canvas } else { p.muted })),
                ),
        );
    popup(trigger, body)
}

// A terminal action closes its whole menu chain. An outside click or Escape
// belongs to the current NSH overlay and can still close a single submenu.
#[derive(Clone, Copy)]
struct Popup {
    root: Signal<bool>,
    query: Signal<Option<Signal<String>>>,
    room_below: Signal<Option<f32>>,
}

pub(crate) fn search_query(query: Signal<String>) -> Option<Signal<Option<f32>>> {
    let popup = use_context::<Popup>()?;
    popup.query.set(Some(query));
    cleanup(move || {
        popup.query.try_set(None);
    });
    Some(popup.room_below)
}

pub fn close_popup() {
    if let Some(popup) = use_context::<Popup>() {
        popup.root.set(false);
    }
}

pub fn menu_action(label: String, activate: impl Fn() + 'static) -> impl IntoElement {
    menu_item()
        .app_class(crate::menu::item_class())
        .w_full()
        .accessibility_label(label.clone())
        .on_select(activate)
        .child(text(label).flex_1().truncate())
}

pub fn popup(
    trigger: impl IntoElement,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    let open = signal(false);
    let parent = use_context::<Popup>();
    let popup = Popup {
        root: parent.map_or(open, |parent| parent.root),
        query: signal(None),
        room_below: signal(None),
    };
    let change = move |next, reason| {
        // Desktop overlays can receive Escape before the Command.
        // Keep the input mounted while clearing its query.
        if matches!(reason, OpenChangeReason::Cancel)
            && let Some(query) = popup.query.get_untracked()
            && query.with_untracked(|text| !text.is_empty())
        {
            query.set(String::new());
            return;
        }
        open.set(next);
    };
    let panel = dynamic(move || {
        provide_context(popup);
        view()
            .w(move || px((window().width.0 - 28.).clamp(1., 270.)))
            .p(px(2.))
            .child(body())
    });
    if parent.is_some() {
        return submenu()
            .trigger(trigger)
            .offset(px(4.))
            .open(move || Some(open.get()))
            .on_open_change(move |e: &SubmenuEvent| {
                let SubmenuEvent::OpenChange(next, reason) = e;
                change(*next, *reason);
            })
            .child(panel)
            .into_element();
    }
    menu()
        .trigger(trigger)
        .open(move || Some(open.get()))
        .on_position(move |e: &MenuEvent| {
            if let MenuEvent::Position(side, _, available) = e {
                popup
                    .room_below
                    .set((*side == Placement::Bottom).then_some(available.height.0));
            }
        })
        .on_open_change(move |e: &MenuEvent| {
            if let MenuEvent::OpenChange(next, reason) = e {
                change(*next, *reason);
            }
        })
        .align(Align::Start)
        .offset(px(4.))
        .margin(px(8.))
        .popup_class(|| Some(format!("{} max-h-[420px]", crate::menu::popup_class()).into()))
        .child(panel)
        .into_element()
}
