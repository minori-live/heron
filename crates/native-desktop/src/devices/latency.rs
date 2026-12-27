use super::{AudioRuntime, AudioSession, ControlCommand, ControlResult, Selection, action, row};
use crate::i18n::{formatted, message};
use heron_dsp_runtime::protocol::RoundTripLatencyMeasurementRequest;
use heron_native_ui::palette;
use nsh_core::prelude::*;
use std::{sync::Arc, time::Duration};

fn frames(count: Option<u32>) -> String {
    count.map_or_else(
        || message("—"),
        |count| formatted("{count} frames", &[("count", count.to_string())]),
    )
}

fn metric(
    label: &'static str,
    value: impl Fn() -> Option<f64> + 'static,
    detail: impl Fn() -> String + 'static,
) -> impl IntoElement {
    view()
        .p(px(13.))
        .gap(px(4.))
        .border_1()
        .border_color(|| rgb(palette().border))
        .bg(|| rgb(palette().daw_surface))
        .rounded(px(16.))
        .style_with(|s| {
            if window().width.0 >= 1120. {
                s.flex_1()
            } else {
                s
            }
        })
        .child(super::field_label(label))
        .child(
            text(move || {
                value().map_or_else(
                    || message("—"),
                    |ms| formatted("{value} ms", &[("value", format!("{ms:.2}"))]),
                )
            })
            .font_family("Cascadia Mono")
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(|| rgb(palette().action)),
        )
        .child(
            text(detail)
                .text_size(px(7.))
                .text_color(|| rgb(palette().faint)),
        )
}

pub(super) fn readout(runtime: Signal<Option<AudioRuntime>>) -> impl IntoElement {
    let pair = || {
        view().gap(px(8.)).style_with(|s| {
            if window().width.0 >= 1120. {
                s.flex_row()
            } else {
                s
            }
        })
    };
    row(
        "Latency",
        "Reported by the running Rust engine from CPAL timestamps and the live ring-buffer fill.",
        view()
            .gap(px(8.))
            .child(
                pair()
                    .child(metric(
                        "Output latency",
                        move || runtime.get()?.output_latency_ms,
                        move || {
                            formatted(
                                "Output callback → DAC · {frames}",
                                &[(
                                    "frames",
                                    frames(runtime.get().and_then(|r| r.output_buffer_size)),
                                )],
                            )
                        },
                    ))
                    .child(metric(
                        "Round-trip latency",
                        move || runtime.get()?.estimated_round_trip_latency_ms,
                        || message("ADC → input → ring → graph → output → DAC"),
                    )),
            )
            .child(
                pair()
                    .child(metric(
                        "Input latency",
                        move || runtime.get()?.input_latency_ms,
                        move || {
                            formatted(
                                "ADC → input callback · {frames}",
                                &[(
                                    "frames",
                                    frames(runtime.get().and_then(|r| r.input_buffer_size)),
                                )],
                            )
                        },
                    ))
                    .child(metric(
                        "Ring-buffer latency",
                        move || runtime.get()?.ring_buffer_latency_ms,
                        move || {
                            let state = runtime.get();
                            format!(
                                "{} / {}",
                                frames(state.as_ref().and_then(|r| r.ring_buffer_fill_frames)),
                                frames(state.and_then(|r| r.ring_buffer_capacity_frames))
                            )
                        },
                    )),
            ),
    )
}

pub(super) fn panel(
    audio: Arc<AudioSession>,
    s: Selection,
    status: Signal<String>,
) -> impl IntoElement {
    let input = signal(1u32);
    let output = signal(1u32);
    let pending = signal(false);
    let result = signal(String::new());
    let port = move |is_input: bool, channel: Signal<u32>| {
        dynamic(move || {
            let count = s.devices.with(|list| {
                list.as_ref()
                    .and_then(|list| {
                        let (choices, id) = if is_input {
                            (&list.inputs, s.input.get())
                        } else {
                            (&list.outputs, s.output.get())
                        };
                        choices.iter().find(|d| d.id == id)?.channel_count
                    })
                    .unwrap_or(0)
            });
            crate::app::settings_choice(
                false,
                crate::i18n::message(if is_input {
                    "Input channel"
                } else {
                    "Output channel"
                }),
                (1..=count)
                    .map(|n| (n.to_string(), n.to_string()))
                    .collect(),
                channel.get().to_string(),
                move |v| {
                    if let Ok(n) = v.parse() {
                        channel.set(n)
                    }
                },
            )
        })
    };
    let start = action("Measure round trip", move || {
        if pending.get_untracked() {
            return;
        }
        let a = audio.clone();
        pending.set(true);
        result.set(String::new());
        s.tasks.spawn(async move {
            let mut command = ControlCommand::StartRoundTripLatencyMeasurement {
                request: RoundTripLatencyMeasurementRequest {
                    input_channel: input.get_untracked(),
                    output_channel: output.get_untracked(),
                },
            };
            loop {
                match a.request(command).await {
                    Ok(ControlResult::RoundTripLatencyMeasurement { measurement: m }) => {
                        if let Some(ms) = m.measured_round_trip_latency_ms {
                            result.set(format!("{ms:.2} ms"));
                            break;
                        }
                        if let Some(e) = m.failure {
                            result.set(e);
                            break;
                        }
                        result.set(m.status.clone());
                        if !matches!(m.status.as_str(), "measuring" | "preparing") {
                            break;
                        }
                    }
                    Ok(ControlResult::Accepted) => {}
                    Err(e) => {
                        status.set(e);
                        break;
                    }
                    _ => break,
                }
                timer(Duration::from_millis(150)).await;
                command = ControlCommand::RoundTripLatencyMeasurementSnapshot;
            }
            pending.set(false);
        });
    });
    row(
        "Physical loopback",
        "Measure actual hardware round-trip latency with a direct output-to-input cable.",
        view()
            .gap_2()
            .disabled(move || pending.get())
            .child(
                crate::i18n::caption(
                    "Connect the selected hardware output directly to the selected hardware input. Lower monitor volume first—the test emits a short probe.",
                )
                .text_size(px(9.))
                .text_color(|| rgb(palette().muted)),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(view().flex_1().gap(px(7.)).child(super::field_label("Output channel")).child(port(false, output)))
                    .child(view().flex_1().gap(px(7.)).child(super::field_label("Input channel")).child(port(true, input))),
            )
            .child(start)
            .child(text(move || result.get()).text_size(px(12.))),
    )
}
