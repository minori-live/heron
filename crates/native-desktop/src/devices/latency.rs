use super::{AudioSession, ControlCommand, ControlResult, Selection, action, row};
use heron_dsp_runtime::protocol::RoundTripLatencyMeasurementRequest;
use nsh_core::prelude::*;
use std::{sync::Arc, time::Duration};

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
            heron_native_ui::choice(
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
    let start = action("Measure round-trip latency", move || {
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
        "Round-trip latency",
        "Connect the selected output to the selected input.",
        view()
            .gap_2()
            .disabled(move || pending.get())
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(view().flex_1().child(port(true, input)))
                    .child(view().flex_1().child(port(false, output))),
            )
            .child(start)
            .child(text(move || result.get()).text_size(px(12.))),
    )
}
