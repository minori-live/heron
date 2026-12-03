use super::{Shell, action, settings};
use crate::{
    document::{Edit, Snapshot},
    i18n::message,
    studio::Tab,
};
use heron_native_ui::palette;
use heron_project_document::StudioConfiguration;
use nsh_base::button;
use nsh_core::prelude::*;
use std::rc::Rc;

mod form;
mod navigation;

#[derive(Clone, PartialEq, Eq)]
struct Values {
    config: StudioConfiguration,
    numerator: u8,
    denominator: u8,
}

impl Values {
    fn read(snapshot: &Snapshot) -> Self {
        let meter = snapshot.musical.time_signature_events[0];
        Self {
            config: snapshot.configuration.clone(),
            numerator: meter.numerator,
            denominator: meter.denominator,
        }
    }
}

#[derive(Clone, Copy)]
struct Draft {
    name: Signal<String>,
    rate: Signal<u32>,
    numerator: Signal<Option<f64>>,
    denominator: Signal<u8>,
    aggregate: Signal<bool>,
}

impl Draft {
    fn new(values: &Values) -> Self {
        Self {
            name: signal(values.config.name.clone()),
            rate: signal(values.config.sample_rate),
            numerator: signal(Some(f64::from(values.numerator))),
            denominator: signal(values.denominator),
            aggregate: signal(values.config.aggregate_waveform),
        }
    }

    fn reset(self, values: &Values) {
        self.name.set(values.config.name.clone());
        self.rate.set(values.config.sample_rate);
        self.numerator.set(Some(f64::from(values.numerator)));
        self.denominator.set(values.denominator);
        self.aggregate.set(values.config.aggregate_waveform);
    }

    fn values(self) -> Option<Values> {
        let name = self.name.get();
        let numerator = self.numerator.get()?;
        if name.trim().is_empty() || !(1.0..=32.0).contains(&numerator) || numerator.fract() != 0.0
        {
            return None;
        }
        Some(Values {
            config: StudioConfiguration {
                name: name.trim().into(),
                sample_rate: self.rate.get(),
                aggregate_waveform: self.aggregate.get(),
            },
            numerator: numerator as u8,
            denominator: self.denominator.get(),
        })
    }
}

pub(super) fn panel(shell: Rc<Shell>) -> impl IntoElement {
    let tab = shell.tab;
    let status = shell.status;
    let studio = shell.studio.clone();
    let state = studio.state;
    let busy = studio.busy;
    let Some(initial) = state.with_untracked(|s| s.as_ref().map(Values::read)) else {
        return view().into_element();
    };
    let draft = Draft::new(&initial);
    let baseline = signal(initial);
    let submitted = signal(false);
    effect(move || {
        if let Some(next) = state.with(|s| s.as_ref().map(Values::read))
            && baseline.with_untracked(|old| old != &next)
        {
            draft.reset(&next);
            baseline.set(next);
        }
    });
    let has_changes = move || baseline.with(|v| draft.values().as_ref() != Some(v));
    let apply = move || {
        if !has_changes() || busy.get_untracked() {
            return;
        }
        let Some(v) = draft.values() else { return };
        submitted.set(true);
        studio.edit(Edit::Configuration(v.config, v.numerator, v.denominator));
    };
    let actions = view()
        .flex_row()
        .items_center()
        .gap(px(9.))
        .child(
            text(move || {
                if !submitted.get() || busy.get() {
                    return String::new();
                }
                let error = status.get();
                if !error.is_empty() {
                    error
                } else if !has_changes() {
                    message("Changes saved")
                } else {
                    String::new()
                }
            })
            .text_size(px(10.))
            .text_color(move || {
                rgb(if status.get().is_empty() {
                    palette().input
                } else {
                    palette().record
                })
            }),
        )
        .child(when(has_changes, move || {
            action("Cancel", move || tab.set(Tab::Arrange))
        }))
        .child(
            button()
                .h(px(25.))
                .px(px(17.))
                .rounded(px(13.))
                .items_center()
                .justify_center()
                .accessibility_label(message("Save changes"))
                .disabled(move || busy.get() || !has_changes() || draft.values().is_none())
                .bg(move || {
                    rgb(
                        if has_changes() && !busy.get() && draft.values().is_some() {
                            palette().text
                        } else {
                            palette().subtle
                        },
                    )
                })
                .on_press(apply)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.))
                        .child(navigation::save_icon())
                        .child(
                            text(move || {
                                message(if submitted.get() && busy.get() {
                                    "Saving…"
                                } else {
                                    "Save changes"
                                })
                            })
                            .text_color(|| rgb(palette().canvas))
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD),
                        ),
                ),
        );
    view()
        .flex_1()
        .min_h(px(0.))
        .bg(|| rgb(palette().daw_canvas))
        .child(settings::header("Project settings", tab, actions))
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .style_with(|s| {
                    if window().width.0 > 640. {
                        s.flex_row()
                    } else {
                        s
                    }
                })
                .child(navigation::categories())
                .child(navigation::pages())
                .child(
                    scroll()
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .child(form::general(draft)),
                ),
        )
        .into_element()
}
