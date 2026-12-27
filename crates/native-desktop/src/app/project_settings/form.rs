use super::*;
use heron_project_document::PROJECT_SAMPLE_RATES;
use nsh_base::number_input;
use nsh_core::element::input;

fn note(label: &'static str) -> impl IntoElement {
    text(move || message(label))
        .text_size(px(7.))
        .line_height(px(10.5))
        .text_color(|| rgb(palette().faint))
}

fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(7.))
        .child(settings::eyebrow(label, false).line_height(px(8.)))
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
            .h(px(40.))
            .px(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(|| rgb(palette().border))
            .bg(|| rgb(palette().data_control))
            .caret_color(|| rgb(palette().action))
            .style_with(motion::fast)
            .hover(|s| {
                s.bg(|| rgb(palette().daw_surface))
                    .border_color(|| rgb(palette().strong))
            })
            .focus_visible(feedback::focus_ring)
            .text_size(px(9.)),
    );
    let rate = field(
        "Sample rate",
        dynamic(move || {
            let options = PROJECT_SAMPLE_RATES
                .map(|r| (r.to_string(), format!("{},{:03} Hz", r / 1000, r % 1000)))
                .into();
            settings::settings_choice(
                true,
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
            .controls_right(true)
            .input_class("h-full flex-1 px-3 text-[9px]")
            .controls_class("hidden")
            .w_full()
            .h(px(40.))
            .rounded(px(10.))
            .border_1()
            .border_color(|| rgb(palette().border))
            .bg(|| rgb(palette().data_control))
            .style_with(motion::fast)
            .hover(|s| {
                s.bg(|| rgb(palette().daw_surface))
                    .border_color(|| rgb(palette().strong))
            })
            .focus_within(feedback::focus_ring)
            .on_change(move |v: &Option<f64>| draft.numerator.set(*v)),
    );
    let d = field(
        "Meter denominator",
        dynamic(move || {
            settings::settings_choice(
                true,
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
        .gap(px(7.))
        .child(rate)
        .child(note("Existing assets remain unchanged."))
        .child(
            view()
                .mt(px(11.))
                .gap(px(18.))
                .style_with(|s| {
                    if window().width.0 >= 1120. {
                        s.flex_row()
                    } else {
                        s
                    }
                })
                .child(
                    view()
                        .style_with(|s| {
                            if window().width.0 >= 1120. {
                                s.flex_1()
                            } else {
                                s
                            }
                        })
                        .child(n),
                )
                .child(
                    view()
                        .style_with(|s| {
                            if window().width.0 >= 1120. {
                                s.flex_1()
                            } else {
                                s
                            }
                        })
                        .child(d),
                ),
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
        settings::settings_choice(
            true,
            message("Waveform channels"),
            options,
            selected.into(),
            move |value| draft.aggregate.set(value == "aggregate"),
        )
    });
    let display = view()
        .gap(px(7.))
        .child(field("Waveform channels", waveform))
        .child(note(
            "Separate mode creates one lane per channel and remains compatible with future surround formats.",
        ));
    view()
        .child(settings::section(Some("Identity"),
            "Project identity",
            "The name shown throughout the workspace and recent project list.",
            identity,
        ))
        .child(settings::section(Some("Session format"),
            "Meter and audio basis",
            "Tempo is edited on the tempo track; these values define new media and the initial musical meter.",
            audio,
        ))
        .child(settings::section(Some("Waveforms"),
            "Channel display",
            "Choose how multichannel audio is represented inside timeline clips.",
            display,
        ))
}
