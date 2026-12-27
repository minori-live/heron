use super::{Shell, settings};
use crate::{
    document::{Edit, Snapshot},
    i18n::message,
};
use heron_native_ui::palette;
use heron_project_document::StudioConfiguration;
use nsh_base::button;
use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
};
use std::rc::Rc;

mod form;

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
    let feedback = text(move || {
        if !submitted.get() || busy.get() {
            String::new()
        } else if !status.with(String::is_empty) {
            status.get()
        } else if !has_changes() {
            message("Changes saved")
        } else {
            String::new()
        }
    })
    .max_w(move || px((window().width.0 - 380.).clamp(0., 280.)))
    .truncate()
    .text_size(px(8.))
    .font_weight(FontWeight::SEMIBOLD)
    .text_color(move || {
        rgb(if status.with(String::is_empty) {
            palette().action
        } else {
            palette().record
        })
    });
    let label = text(move || {
        message(if submitted.get() && busy.get() {
            "Saving…"
        } else {
            "Save changes"
        })
    })
    .text_size(px(9.))
    .text_color(|| rgb(palette().emphasis_text))
    .font_weight(FontWeight::SEMIBOLD);
    let save = button()
        .min_h(px(24.))
        .rounded(px(20.))
        .px(px(20.))
        .bg(|| rgb(palette().emphasis))
        .disabled(move || busy.get() || !has_changes() || draft.values().is_none())
        .accessibility_label(message("Save changes"))
        .app_class("disabled:opacity-55 focus-visible:outline-2 hover:opacity-90 active:opacity-75")
        .items_center()
        .justify_center()
        .on_press(apply)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .child(dynamic(save_icon))
                .child(label),
        );
    let actions = view()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(feedback)
        .child(save);
    settings::project(tab, shell.live, actions, form::general(draft)).into_element()
}

fn save_icon() -> impl IntoElement {
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#{:06x}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h12l4 4v12a2 2 0 0 1-2 2Z"/><path d="M7 3v6h9V3M7 21v-8h10v8"/></svg>"##,
        palette().emphasis_text,
    );
    svg(ImageSrc::svg_markup(&data)).w(px(14.)).h(px(14.))
}
