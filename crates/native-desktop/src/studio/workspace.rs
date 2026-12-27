use super::{Session, mixer, piano_roll, timeline};
use heron_native_ui::palette;
use nsh_core::{prelude::*, storage::Storage};
use std::rc::Rc;

mod inspector;
mod library;
mod notes;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Arrange,
    Settings,
    ProjectSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum)]
pub(crate) enum RightPanel {
    Media,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum)]
pub(crate) enum Dock {
    Mixer,
    PianoRoll,
}

#[derive(Clone, Copy)]
pub(crate) struct WorkspacePanels {
    pub inspector: Signal<bool>,
    pub right: Signal<Option<RightPanel>>,
    pub dock: Signal<Option<Dock>>,
    extent: Signal<f32>,
    dock_height: Signal<f32>,
    right_width: Signal<f32>,
    pub(crate) markers: Signal<bool>,
    pub(crate) export: Signal<bool>,
}

impl WorkspacePanels {
    pub(super) fn new() -> Self {
        Self {
            inspector: signal(false),
            right: signal(None),
            dock: signal(Some(Dock::Mixer)),
            extent: signal(600.),
            dock_height: signal(284.),
            right_width: signal(320.),
            markers: signal(false),
            export: signal(false),
        }
    }
    pub(crate) fn restore(self) {
        self.inspector
            .set(Storage::get_item("studio-inspector") == Some("open".into()));
        self.right
            .set(match Storage::get_item("studio-right-panel").as_deref() {
                Some("media") => Some(RightPanel::Media),
                Some("notes") => Some(RightPanel::Notes),
                _ => None,
            });
        self.dock
            .set(match Storage::get_item("studio-dock").as_deref() {
                Some("closed") => None,
                Some("piano") => Some(Dock::PianoRoll),
                _ => Some(Dock::Mixer),
            });
        if let Some(h) = Storage::get_item("studio-dock-height")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|h| h.is_finite())
        {
            self.dock_height.set(h.clamp(190., 480.));
        }
        if let Some(w) = Storage::get_item("studio-panel-width")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|w| w.is_finite())
        {
            self.right_width.set(w.clamp(260., 480.));
        }
        effect(move || {
            let _ = Storage::set_item(
                "studio-inspector",
                if self.inspector.get() {
                    "open"
                } else {
                    "closed"
                },
            );
            let _ = Storage::set_item(
                "studio-right-panel",
                match self.right.get() {
                    None => "closed",
                    Some(RightPanel::Media) => "media",
                    Some(RightPanel::Notes) => "notes",
                },
            );
            let _ = Storage::set_item(
                "studio-dock",
                match self.dock.get() {
                    None => "closed",
                    Some(Dock::Mixer) => "mixer",
                    Some(Dock::PianoRoll) => "piano",
                },
            );
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum, Default)]
pub enum StudioPart {
    Inspector,
    Timeline,
    Mixer,
    PianoRoll,
    Media,
    Notes,
    #[default]
    Center,
    Dock,
    Sidebar,
}

pub(crate) fn workspace_part(
    session: Rc<Session>,
    part: StudioPart,
    children: Prop<Children>,
) -> impl IntoElement {
    let panels = session.panels;
    match part {
        StudioPart::Inspector => inspector::panel(session).into_element(),
        StudioPart::Timeline => timeline::panel(session).into_element(),
        StudioPart::Mixer => mixer::console(session).into_element(),
        StudioPart::PianoRoll => piano_roll::view(session).into_element(),
        StudioPart::Media => library::panel(session).into_element(),
        StudioPart::Notes => notes::panel(session).into_element(),
        StudioPart::Center => view()
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .on_layout(move |b: &Bounds<Points>| {
                if panels.extent.get_untracked() != b.size.height.0 {
                    panels.extent.set(b.size.height.0);
                }
            })
            .child(children)
            .into_element(),
        StudioPart::Dock => view()
            .flex_shrink_0()
            .bg(rgb(palette().surface))
            .child(resize_handle(
                panels.dock_height,
                false,
                "Resize editor",
                190.,
                480.,
                284.,
            ))
            .child(
                view()
                    .h(move || {
                        px(panels
                            .dock_height
                            .get()
                            .min((panels.extent.get() - 100.).max(90.)))
                    })
                    .overflow_hidden()
                    .child(children),
            )
            .into_element(),
        StudioPart::Sidebar => view()
            .flex_row()
            .flex_shrink_0()
            .child(resize_handle(
                panels.right_width,
                true,
                "Resize panel",
                260.,
                480.,
                320.,
            ))
            .child(
                view()
                    .w(move || px(panels.right_width.get().min(window().width.0 * 0.42)))
                    .overflow_hidden()
                    .bg(rgb(palette().surface))
                    .child(children),
            )
            .into_element(),
    }
}
fn resize_handle(
    value: Signal<f32>,
    horizontal: bool,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> impl IntoElement {
    let p = palette();
    let start = signal((0f32, 0f32));
    let storage_key = if horizontal {
        "studio-panel-width"
    } else {
        "studio-dock-height"
    };
    let persist = move || {
        let _ = Storage::set_item(storage_key, value.get_untracked().to_string());
    };
    let position = move |e: &ResponderEvent| if horizontal { e.page.x.0 } else { e.page.y.0 };
    let apply = move |e: &ResponderEvent| {
        let (v, at) = start.get_untracked();
        value.set((v + at - position(e)).round().clamp(min, max));
    };
    let mut handle = view()
        .flex_shrink_0()
        .bg(rgb(p.border))
        .items_center()
        .justify_center()
        .focusable(true)
        .label(crate::i18n::message(label))
        .claim_touches(TouchClaim::on_start())
        .keep_touches(true)
        .on_responder_grant(move |e: &ResponderEvent| {
            start.set((value.get_untracked(), position(e)))
        })
        .on_responder_move(apply)
        .on_responder_release(move |e: &ResponderEvent| {
            apply(e);
            persist();
        })
        .on_responder_terminate(move |_: &ResponderEvent| value.set(start.get_untracked().0))
        .on_key_down(move |e: &KeyEvent| {
            let increment = match e.key.as_ref() {
                "ArrowLeft" if horizontal => 8.,
                "ArrowRight" if horizontal => -8.,
                "ArrowUp" if !horizontal => 8.,
                "ArrowDown" if !horizontal => -8.,
                "Home" => {
                    value.set(default);
                    persist();
                    return;
                }
                _ => return,
            };
            value.set((value.get_untracked() + increment).clamp(min, max));
            persist();
        });
    handle = if horizontal {
        handle.w(px(4.))
    } else {
        handle
            .h(px(5.))
            .border_t_1()
            .border_color(rgb(p.strong))
            .child(view().w(px(32.)).h(px(1.)).bg(rgb(p.faint)))
    };
    handle
}
