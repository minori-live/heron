use crate::{
    app::{action, dialog},
    i18n::{caption, message},
    studio::Tab,
};
use heron_native_ui::palette;
use nsh_core::{prelude::*, storage::Storage};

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
    pub auto: Signal<bool>,
}
impl Tour {
    pub fn new() -> Self {
        Self {
            step: signal(None),
            auto: signal(Storage::get_item("studio-tour-auto").as_deref() != Some("false")),
        }
    }
    pub fn open(self) {
        self.step.set(Some(0))
    }
    fn close(self) {
        let _ = Storage::set_item("studio-tour-seen", "true");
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
    pub fn overlay(self) -> impl IntoElement {
        dynamic(move || {
            let n = self.step.get()?;
            let (title, description) = STEPS[n];
            let next = if n + 1 == STEPS.len() { "Done" } else { "Next" };
            let card = view()
                .absolute()
                .style_with(move |s| {
                    let bounds = window();
                    let width = bounds.width.0;
                    let height = bounds.height.0;
                    let card_w = 384f32.min((width - 32.).max(1.));
                    let (x, y) = match n {
                        2 => (width * 0.21, 96.),
                        3 => (width * 0.40, 96.),
                        4 => (16., 96.),
                        5 => (80., 96.),
                        6 => (width - card_w - 16., 96.),
                        _ => ((width - card_w) * 0.5, (height - 186.) * 0.5),
                    };
                    let top = y.clamp(16., (height - 226.).max(16.));
                    s.left(px(x.clamp(16., (width - card_w - 16.).max(16.))))
                        .top(px(top))
                        .w(px(card_w))
                        .max_h(px((height - top - 16.).max(1.)))
                })
                .rounded(px(12.))
                .overflow_hidden()
                .shadow_lg()
                .bg(|| rgb(palette().surface))
                .border_1()
                .border_color(|| rgb(palette().border))
                .child(
                    view().h(px(3.)).bg(|| rgb(palette().raised)).child(
                        view()
                            .h_full()
                            .w(relative((n + 1) as f32 / STEPS.len() as f32))
                            .bg(|| rgb(palette().action)),
                    ),
                )
                .child(
                    scroll().flex_shrink(1.).min_h(px(0.)).child(
                        view()
                            .px(px(20.))
                            .pt(px(12.))
                            .pb(px(16.))
                            .gap(px(10.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        caption(title)
                                            .flex_1()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(dialog::close_button(|| false, move || self.close())),
                            )
                            .child(
                                caption(description)
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .text_color(|| rgb(palette().muted)),
                            )
                            .child(
                                dialog::actions()
                                    .child(
                                        text(format!("{} / {}", n + 1, STEPS.len()))
                                            .text_size(px(12.))
                                            .text_color(|| rgb(palette().muted))
                                            .flex_1(),
                                    )
                                    .child((n > 0).then(|| {
                                        dialog::secondary("Previous", move || {
                                            self.step.set(Some(n - 1))
                                        })
                                    }))
                                    .child(dialog::primary(next, move || {
                                        if n + 1 == STEPS.len() {
                                            self.close()
                                        } else {
                                            self.step.set(Some(n + 1))
                                        }
                                    })),
                            ),
                    ),
                );
            Some(
                nsh_base::dialog()
                    .label(message(title))
                    .close_on_escape(false)
                    .on_cancel(move || self.close())
                    .child(
                        view()
                            .w_full()
                            .h_full()
                            .font_family("Inter")
                            .text_color(|| rgb(palette().text))
                            .bg(rgba(0x08090c60))
                            .child(card),
                    ),
            )
        })
    }
}
