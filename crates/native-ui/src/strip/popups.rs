use crate::palette;
use nsh_base::{MenuEvent, OpenChangeReason, SubmenuEvent, menu, menu_item, submenu};
use nsh_core::prelude::*;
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
        .style_with(crate::motion::fast)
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

pub fn search_query(query: Signal<String>) -> Option<Signal<Option<f32>>> {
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
    anchored(trigger, body, false)
}

pub fn picker_popup(
    trigger: impl IntoElement,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    anchored(trigger, body, true)
}

fn anchored(
    trigger: impl IntoElement,
    body: impl Fn() -> AnyElement + 'static,
    picker: bool,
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
            .w(move || px((window().width.0 - 28.).clamp(1., if picker { 248. } else { 270. })))
            .p(px(if picker { 0. } else { 2. }))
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
        .popup_class(move || {
            Some(
                format!(
                    "{} max-h-[420px]",
                    if picker {
                        crate::menu::picker_class()
                    } else {
                        crate::menu::popup_class()
                    }
                )
                .into(),
            )
        })
        .popup_starting_class(crate::menu::starting_class)
        .child(panel)
        .into_element()
}
