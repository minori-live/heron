use super::*;
use heron_project_document::PROJECT_SAMPLE_RATES;
use navigation::eyebrow;
use nsh_base::{SelectItem, number_input, select};
use nsh_core::element::input;

fn note(label: &'static str, size: f32) -> impl IntoElement {
    text(move || message(label))
        .text_size(px(size))
        .text_color(|| rgb(palette().muted))
}

fn section(
    title: &'static str,
    kicker: &'static str,
    description: &'static str,
    controls: impl IntoElement,
) -> impl IntoElement {
    view()
        .w_full()
        .py(px(25.))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .style_with(|s| {
            if window().width.0 > 1120. {
                s.flex_row().gap(px(48.))
            } else {
                s.gap(px(17.))
            }
        })
        .child(
            view()
                .gap(px(7.))
                .style_with(|s| {
                    if window().width.0 > 1120. {
                        s.w(px(230.)).flex_shrink_0()
                    } else {
                        s
                    }
                })
                .child(eyebrow(kicker, true))
                .child(
                    text(move || message(title))
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD),
                )
                .child(note(description, 9.)),
        )
        .child(view().flex_1().min_w(px(0.)).child(controls))
}

fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(7.))
        .child(eyebrow(label, false))
        .child(control)
}

fn pick(
    label: &'static str,
    options: Vec<(String, String)>,
    selected: String,
    change: impl Fn(&str) + 'static,
) -> impl IntoElement {
    let current = options
        .iter()
        .find(|(key, _)| key == &selected)
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    select()
        .value(Some(SharedString::from(selected)))
        .items(
            options
                .into_iter()
                .map(|(k, v)| SelectItem::new(k, v))
                .collect::<Vec<_>>(),
        )
        .accessibility_label(message(label))
        .trigger(
            view()
                .w_full()
                .h(px(40.))
                .px(px(12.))
                .flex_row()
                .items_center()
                .rounded(px(10.))
                .bg(|| rgb(palette().daw_raised))
                .border_1()
                .border_color(|| rgb(palette().strong))
                .child(
                    text(current)
                        .flex_1()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text("⌄")
                        .text_size(px(13.))
                        .text_color(|| rgb(palette().muted)),
                ),
        )
        .popup_class("rounded-lg border bg-neutral-100 dark:bg-neutral-800")
        .item_class("px-3 py-2 focus:bg-neutral-500/20")
        .on_change(move |value: &Option<SharedString>| {
            if let Some(v) = value {
                change(v.as_ref())
            }
        })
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
            .border_color(|| rgb(palette().strong))
            .bg(|| rgb(palette().daw_raised))
            .text_size(px(10.)),
    );
    let rate = field(
        "Sample rate",
        dynamic(move || {
            let options = PROJECT_SAMPLE_RATES
                .map(|r| (r.to_string(), format!("{},{:03} Hz", r / 1000, r % 1000)))
                .into();
            pick(
                "Sample rate",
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
            .controls_right(true)
            .flex_row()
            .items_center()
            .input_class("h-full flex-1 px-3 text-[10px]")
            .controls_class("hidden")
            .w_full()
            .h(px(40.))
            .rounded(px(10.))
            .border_1()
            .border_color(|| rgb(palette().strong))
            .bg(|| rgb(palette().daw_raised))
            .on_change(move |v: &Option<f64>| draft.numerator.set(*v)),
    );
    let d = field(
        "Meter denominator",
        dynamic(move || {
            pick(
                "Meter denominator",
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
        .child(note("Existing assets remain unchanged.", 8.))
        .child(
            view()
                .mt(px(11.))
                .gap(px(18.))
                .style_with(|s| {
                    if window().width.0 > 1120. {
                        s.flex_row()
                    } else {
                        s
                    }
                })
                .child(view().flex_1().min_w(px(0.)).child(n))
                .child(view().flex_1().min_w(px(0.)).child(d)),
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
        pick(
            "Waveform channels",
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
            8.,
        ));
    let intro = view()
        .max_w(px(900.))
        .gap(px(8.))
        .child(
            text(|| {
                format!(
                    "{}    /    {}",
                    message("Project").to_uppercase(),
                    message("General").to_uppercase()
                )
            })
            .text_color(|| rgb(palette().accent))
            .text_size(px(8.))
            .font_weight(FontWeight::BOLD),
        )
        .child(
            text(|| message("General"))
                .text_size(px(28.))
                .font_weight(FontWeight::BOLD),
        )
        .child(note(
            "Parameters stored inside this project and shared wherever it is opened.",
            10.,
        ));
    let sections = view()
        .max_w(px(900.))
        .mt(px(25.))
        .border_t_1()
        .border_color(|| rgb(palette().border))
        .child(section(
            "Project identity",
            "Identity",
            "The name shown throughout the workspace and recent project list.",
            identity,
        ))
        .child(section(
            "Meter and audio basis",
            "Session format",
            "Tempo is edited on the tempo track; these values define new media and the initial musical meter.",
            audio,
        ))
        .child(section(
            "Channel display",
            "Waveforms",
            "Choose how multichannel audio is represented inside timeline clips.",
            display,
        ));
    view()
        .style_with(|s| {
            s.px(px((window().width.0 * 0.045).clamp(30., 68.)))
                .pt(px(49.))
                .pb(px(60.))
        })
        .child(intro)
        .child(sections)
}
