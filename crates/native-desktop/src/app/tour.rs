use crate::{app::action, i18n::message, studio::Tab};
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
            let anchor = element_ref();
            spawn(async move {
                timer(std::time::Duration::from_millis(30)).await;
                anchor.focus();
            });
            let bounds = window();
            let card_w = 340f32.min(bounds.width.0 - 24.);
            let (x, y) = match n {
                2 => (bounds.width.0 * 0.21, 91.),
                3 => (bounds.width.0 * 0.4, 91.),
                4 => (12., 91.),
                5 => (80., 91.),
                6 => (bounds.width.0 - card_w - 14., 91.),
                _ => (0.5 * (bounds.width.0 - card_w), bounds.height.0 * 0.31),
            };
            Some(
                view()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w_full()
                    .h_full()
                    .bg(rgba(0x00000050))
                    .focusable(true)
                    .element_ref(&anchor)
                    .on_key_down(move |e: &KeyEvent| {
                        if e.key.as_ref() == "Escape" {
                            self.close()
                        }
                    })
                    .child(
                        view()
                            .absolute()
                            .left(px(x.max(8.)))
                            .top(px(y))
                            .w(px(card_w))
                            .p(px(18.))
                            .rounded(px(8.))
                            .shadow_lg()
                            .bg(|| rgb(palette().surface))
                            .gap(px(11.))
                            .child(heron_native_ui::heading(move || message(title)))
                            .child(super::welcome::copy(description, 13.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        text(format!("{} / {}", n + 1, STEPS.len()))
                                            .text_size(px(11.))
                                            .flex_1(),
                                    )
                                    .child(action("Close", move || self.close()))
                                    .child((n > 0).then(|| {
                                        action("Previous", move || self.step.set(Some(n - 1)))
                                    }))
                                    .child(action(
                                        if n + 1 == STEPS.len() { "Done" } else { "Next" },
                                        move || {
                                            if n + 1 == STEPS.len() {
                                                self.close()
                                            } else {
                                                self.step.set(Some(n + 1));
                                            }
                                        },
                                    )),
                            ),
                    ),
            )
        })
    }
}
