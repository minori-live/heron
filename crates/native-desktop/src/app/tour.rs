use super::dialog::DialogTone;
use crate::{
    app::{action, dialog},
    i18n::{caption, message},
    studio::Tab,
};
use heron_native_ui::palette;
use nsh_core::{
    element::{ImageSrc, svg},
    keymap::When,
    prelude::*,
    storage::Storage,
};

#[derive(Clone, Copy)]
pub(super) enum Target {
    Transport = 2,
    Musical,
    Inspector,
    Editors,
    Tools,
}

#[derive(Clone, Copy, PartialEq)]
struct Spot {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

const STEPS: [(&str, &str); 7] = [
    (
        "Welcome to Studio",
        "Take a quick tour of the main controls and work areas used to build a project.",
    ),
    (
        "Arrangement",
        "Arrange tracks and regions on the timeline, move the playhead, and shape the project over time.",
    ),
    (
        "Transport",
        "Return to the start, play, cycle a range, or begin recording from here.",
    ),
    (
        "Musical display",
        "See the current position and edit tempo, time signature, and key signature.",
    ),
    (
        "Inspector",
        "Open the Inspector to edit parameters for the selected track.",
    ),
    (
        "Lower editors",
        "Open the Mixer or Piano Roll in the lower dock while keeping the arrangement visible.",
    ),
    (
        "Project tools",
        "Open Notes or the Media Browser here. Replay this tour any time from Help → Studio Basics.",
    ),
];

#[derive(Clone, Copy)]
pub(super) struct Tour {
    step: Signal<Option<usize>>,
    targets: Signal<[Option<Spot>; STEPS.len()]>,
    pub auto: Signal<bool>,
}
impl Tour {
    pub fn new() -> Self {
        Self {
            step: signal(None),
            targets: signal([None; STEPS.len()]),
            auto: signal(Storage::get_item("studio-tour-auto").as_deref() != Some("false")),
        }
    }
    pub fn open(self) {
        self.step.set(Some(0))
    }
    fn close(self) {
        self.step.set(None)
    }
    pub fn active(self) -> bool {
        self.step.get().is_some()
    }
    pub fn watch(self, state: Signal<Option<crate::document::Snapshot>>, tab: Signal<Tab>) {
        let seen = signal(Storage::get_item("studio-tour-seen").is_some());
        effect(move || {
            if !state.with(Option::is_some) || tab.get() != Tab::Arrange {
                self.step.set(None);
                return;
            }
            if self.auto.get() && !seen.get_untracked() {
                seen.set(true);
                self.open();
            }
        })
    }
    pub fn preference(self) -> impl IntoElement {
        dynamic(move || {
            action(
                format!(
                    "{} · {}",
                    message("Automatically show Studio Basics"),
                    message(if self.auto.get() { "On" } else { "Off" })
                ),
                move || {
                    let next = !self.auto.get_untracked();
                    if Storage::set_item("studio-tour-auto", if next { "true" } else { "false" })
                        .is_ok()
                    {
                        self.auto.set(next);
                    }
                },
            )
        })
    }
    pub(super) fn track(self, target: Target) -> impl Fn(&Bounds<Points>) + 'static {
        move |bounds| {
            // All targets are direct children of the centered 56px transport
            // row. The horizontal frame accounts for responsive group spacing.
            let spot = Spot {
                left: bounds.origin.x.0,
                top: 38. + (56. - bounds.size.height.0) * 0.5,
                width: bounds.size.width.0,
                height: bounds.size.height.0,
            };
            let index = target as usize;
            if self.targets.with_untracked(|all| all[index] != Some(spot)) {
                self.targets.update(|all| all[index] = Some(spot));
            }
        }
    }

    fn next(self, index: usize, total: usize) {
        if index + 1 < total {
            self.step.set(Some(index + 1));
        } else {
            let _ = Storage::set_item("studio-tour-seen", "true");
            self.close();
        }
    }

    pub fn overlay(self) -> impl IntoElement {
        dynamic(move || {
            let step = self.step.get()?;
            let window = window();
            let (width, height) = (window.width.0, window.height.0);
            let narrow = width < 1280.;
            let total = STEPS.len() - usize::from(narrow);
            let index = step.min(total - 1);
            let n = index + usize::from(narrow && index >= Target::Inspector as usize);
            let (title, description) = STEPS[n];
            let next = if index + 1 == total { "Done" } else { "Next" };
            let previous = move || {
                if index > 0 {
                    self.step.set(Some(index - 1));
                }
            };
            let forward = move || self.next(index, total);
            for (key, backwards) in [("left", true), ("right", false)] {
                on_key_with(
                    key,
                    KeyOptions {
                        when: When::Always,
                        ..Default::default()
                    },
                    move |_| if backwards { previous() } else { forward() },
                );
            }
            let target = match n {
                0 => None,
                1 => Some(arrangement(width, height)),
                _ => self.targets.with(|all| all[n]).map(|spot| {
                    if n == Target::Inspector as usize {
                        Spot {
                            left: spot.left + 3.,
                            top: spot.top + 3.,
                            width: 26.,
                            height: 28.,
                        }
                    } else {
                        spot
                    }
                }),
            };
            let card_w = 340f32.min((width - 20.).max(1.));
            let progress = message("{'{{current}}'} of {'{{total}}'}")
                .replace("{'{{current}}'}", &(index + 1).to_string())
                .replace("{'{{total}}'}", &total.to_string());
            let p = palette();
            let mut stage = view()
                .w_full()
                .h_full()
                .font_family("Inter")
                .text_color(rgb(p.text))
                .items_center()
                .justify_center()
                .child(
                    view()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .w_full()
                        .h_full()
                        .on_press(move || self.close())
                        .child(shade(width, height, target)),
                );
            let mut card = view()
                .w(px(card_w))
                .min_h(px(0.))
                .max_h(px((height - 20.).max(1.)))
                .rounded(px(16.))
                .border_1()
                .border_color(rgba(if dark() { 0xffffff17 } else { 0x181c281a }))
                .bg(rgba(if dark() { 0x1d2029ec } else { 0xffffffed }))
                .shadow_lg()
                .overflow_hidden();
            if let Some(target) = target {
                let center = target.left + target.width * 0.5;
                let left = match n {
                    4 => target.left - 8.,
                    6 => target.left + target.width + 8. - card_w,
                    _ => center - card_w * 0.5,
                }
                .clamp(10., (width - card_w - 10.).max(10.));
                let below = target.top + target.height + 18.;
                let top = below.min((height - 196.).max(10.));
                if top >= below {
                    let x = (center - left).clamp(12., (card_w - 12.).max(12.));
                    let fill = if dark() { "#1d2029" } else { "#ffffff" };
                    let arrow = format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="10"><path d="M0 10L9 0L18 10Z" fill="{fill}"/></svg>"#
                    );
                    stage = stage.child(
                        svg(ImageSrc::svg_markup(&arrow))
                            .absolute()
                            .left(px(left + x - 9.))
                            .top(px(top - 9.))
                            .w(px(18.))
                            .h(px(10.)),
                    );
                }
                card = card
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .max_h(px((height - top - 10.).max(1.)));
            }
            let card = card
                .child(
                    scroll().flex_shrink(1.).min_h(px(0.)).child(
                        view()
                            .p(px(15.))
                            .gap(px(5.))
                            .child(
                                view().pr(px(20.)).child(
                                    caption(title)
                                        .text_size(px(16.))
                                        .line_height(px(23.))
                                        .letter_spacing(px(-0.32))
                                        .font_weight(FontWeight::BOLD),
                                ),
                            )
                            .child(
                                caption(description)
                                    .text_size(px(14.))
                                    .line_height(px(22.4))
                                    .text_color(rgb(p.subtle)),
                            )
                            .child(
                                view()
                                    .mt(px(10.))
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(4.))
                                    .items_center()
                                    .justify_end()
                                    .child(
                                        text(progress)
                                            .flex_1()
                                            .min_w(px(50.))
                                            .text_size(px(13.))
                                            .line_height(px(20.8))
                                            .text_color(rgb(p.subtle)),
                                    )
                                    .child(
                                        view()
                                            .rounded(px(12.))
                                            .bg(rgba(if dark() { 0xffffff09 } else { 0x181c280b }))
                                            .child(
                                                dialog::compact(
                                                    "Previous",
                                                    DialogTone::Secondary,
                                                    previous,
                                                )
                                                .disabled(index == 0),
                                            ),
                                    )
                                    .child(dialog::compact(next, DialogTone::Primary, forward)),
                            ),
                    ),
                )
                .child(
                    nsh_base::button()
                        .absolute()
                        .right(px(4.))
                        .top(px(4.))
                        .size(px(24.))
                        .rounded(px(12.))
                        .items_center()
                        .justify_center()
                        .accessibility_label(message("Close"))
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .on_press(move || self.close())
                        .child(
                            text("×")
                                .text_size(px(18.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(p.subtle)),
                        ),
                );
            Some(
                nsh_base::dialog()
                    .label(message(title))
                    .close_on_escape(false)
                    .on_cancel(move || self.close())
                    .child(stage.child(card)),
            )
        })
    }
}

fn arrangement(width: f32, height: f32) -> Spot {
    let saved = |key, default| {
        Storage::get_item(key)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    };
    let left = if Storage::get_item("studio-inspector").as_deref() == Some("open") {
        214.
    } else {
        0.
    };
    let right = match Storage::get_item("studio-right-panel").as_deref() {
        Some("notes" | "media") => saved("studio-panel-width", 320.).clamp(260., 480.) + 6.,
        _ => 0.,
    };
    let available = (height - 38. - 56. - 25.).max(0.);
    let dock = if Storage::get_item("studio-dock").as_deref() == Some("closed") {
        0.
    } else {
        saved("studio-dock-height", 284.)
            .clamp(190., 480.)
            .min((available - 100.).max(90.))
            + 6.
    };
    Spot {
        left,
        top: 94.,
        width: (width - left - right).max(0.),
        height: (available - dock).max(0.),
    }
}

fn shade(width: f32, height: f32, spot: Option<Spot>) -> AnyElement {
    let Some(spot) = spot else {
        return view().w_full().h_full().bg(rgba(0x000000b3)).into_element();
    };
    let left = spot.left - 8.;
    let top = spot.top - 8.;
    let right = spot.left + spot.width + 8.;
    let bottom = spot.top + spot.height + 8.;
    let r = 10f32.min((right - left) / 2.).min((bottom - top) / 2.);
    let (x0, x1, y0, y1) = (left + r, right - r, top + r, bottom - r);
    let mask = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
        <path fill="black" fill-opacity=".7" fill-rule="evenodd" d="M0 0 H{width} V{height} H0 Z M{x0} {top} H{x1} Q{right} {top} {right} {y0} V{y1} Q{right} {bottom} {x1} {bottom} H{x0} Q{left} {bottom} {left} {y1} V{y0} Q{left} {top} {x0} {top} Z"/>
    </svg>"#
    );
    svg(ImageSrc::svg_markup(&mask))
        .w_full()
        .h_full()
        .into_element()
}
