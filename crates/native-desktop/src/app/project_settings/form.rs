use super::*;
use heron_native_ui::{
    choice,
    icons::{Icon, glyph},
};
use heron_project_document::PROJECT_SAMPLE_RATES;
use nsh_base::number_input;
use nsh_core::element::input;

fn note(label: &'static str) -> impl IntoElement {
    text(move || message(label))
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(|| rgb(palette().muted))
}

fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(6.))
        .child(
            text(move || message(label))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(control)
}

pub(super) fn general(draft: Draft) -> impl IntoElement {
    let identity = field(
        "Project name",
        input()
            .label(message("Project name"))
            .value(draft.name)
            .on_change(move |name: &str| draft.name.set(name.into()))
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .rounded(px(5.))
            .border_1()
            .border_color(|| rgb(palette().strong))
            .bg(|| rgb(palette().surface))
            .caret_color(|| rgb(palette().action))
            .app_class("focus-visible:outline-2")
            .text_size(px(13.)),
    );
    let rate = field(
        "Sample rate",
        dynamic(move || {
            let options = PROJECT_SAMPLE_RATES
                .map(|r| (r.to_string(), format!("{},{:03} Hz", r / 1000, r % 1000)))
                .into();
            choice(
                message("Sample rate"),
                options,
                draft.rate.get().to_string(),
                move |s| {
                    if let Ok(v) = s.parse() {
                        draft.rate.set(v)
                    }
                },
            )
        }),
    );
    let step = "w-[30px] h-full items-center justify-center disabled:opacity-40 hover:opacity-75";
    let n = field(
        "Meter numerator",
        number_input()
            .value(move || draft.numerator.get())
            .min(Some(1.))
            .max(Some(32.))
            .step(1.)
            .accessibility_label(message("Meter numerator"))
            .flex_row()
            .items_center()
            .input_class("h-full flex-1 text-center text-[13px]")
            .decrement_button_class(step)
            .decrement_button(dynamic(|| glyph(Icon::Minus, 14., palette().muted)))
            .increment_button_class(step)
            .increment_button(dynamic(|| glyph(Icon::Plus, 14., palette().muted)))
            .w_full()
            .h(px(32.))
            .rounded(px(5.))
            .border_1()
            .border_color(|| rgb(palette().strong))
            .bg(|| rgb(palette().surface))
            .on_change(move |v: &Option<f64>| draft.numerator.set(*v)),
    );
    let d = field(
        "Meter denominator",
        dynamic(move || {
            choice(
                message("Meter denominator"),
                [1, 2, 4, 8, 16, 32]
                    .map(|val| (val.to_string(), val.to_string()))
                    .into(),
                draft.denominator.get().to_string(),
                move |s| {
                    if let Ok(v) = s.parse() {
                        draft.denominator.set(v)
                    }
                },
            )
        }),
    );
    let audio = view()
        .gap(px(6.))
        .child(rate)
        .child(note("Existing assets remain unchanged."))
        .child(
            view()
                .mt(px(8.))
                .flex_row()
                .flex_wrap()
                .gap(px(12.))
                .child(view().flex_1().min_w(px(140.)).child(n))
                .child(view().flex_1().min_w(px(140.)).child(d)),
        );
    let waveform = dynamic(move || {
        let options = vec![
            ("separate".into(), message("Separate channels")),
            ("aggregate".into(), message("Combined peak envelope")),
        ];
        let selected = if draft.aggregate.get() {
            "aggregate"
        } else {
            "separate"
        };
        choice(
            message("Waveform channels"),
            options,
            selected.into(),
            move |value| draft.aggregate.set(value == "aggregate"),
        )
    });
    let display = view()
        .gap(px(6.))
        .child(field("Waveform channels", waveform))
        .child(note(
            "Separate mode creates one lane per channel and remains compatible with future surround formats.",
        ));
    view()
        .child(note("Parameters stored inside this project and shared wherever it is opened."))
        .child(settings::form_row(
            "Project identity",
            "The name shown throughout the workspace and recent project list.",
            identity,
        ))
        .child(settings::form_row(
            "Meter and audio basis",
            "Tempo is edited on the tempo track; these values define new media and the initial musical meter.",
            audio,
        ))
        .child(settings::form_row(
            "Channel display",
            "Choose how multichannel audio is represented inside timeline clips.",
            display,
        ))
}
