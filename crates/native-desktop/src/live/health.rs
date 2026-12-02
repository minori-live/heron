use super::Session;
use crate::i18n::{formatted, message};
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use nsh_core::prelude::*;
use std::{rc::Rc, time::Duration};

pub(super) fn panel(session: Rc<Session>) -> impl IntoElement {
    let state = session.state;
    when(
        move || state.with(|s| s.as_ref().is_some_and(|v| v.running)),
        move || {
            let health = signal(String::new());
            let session = session.clone();
            spawn(async move {
                loop {
                    let mut details = Vec::new();
                    if let Ok(ControlResult::AudioRuntime { runtime }) = session
                        .audio
                        .request(ControlCommand::AudioEngineSnapshot)
                        .await
                    {
                        if runtime.state == "running" {
                            details.push(formatted(
                                "{rate} Hz · {xruns} XRUNs",
                                &[
                                    (
                                        "rate",
                                        runtime.output_sample_rate.unwrap_or_default().to_string(),
                                    ),
                                    ("xruns", runtime.xruns.to_string()),
                                ],
                            ));
                        } else {
                            details.push(message("Audio device stopped"));
                        }
                    }
                    let expected = state.with_untracked(|s| {
                        s.as_ref()
                            .map(|s| s.rig.config.enabled_midi_devices.clone())
                            .unwrap_or_default()
                    });
                    if !expected.is_empty()
                        && let Ok(ControlResult::MidiInputSnapshot { midi_input }) = session
                            .audio
                            .request(ControlCommand::MidiInputSnapshot)
                            .await
                    {
                        for id in expected {
                            let port = midi_input.ports.iter().find(|p| p.id == id);
                            if !port.is_some_and(|p| p.connected) {
                                details.push(formatted(
                                    "MIDI disconnected: {name}",
                                    &[("name", port.map(|p| p.name.clone()).unwrap_or(id))],
                                ));
                            }
                        }
                    }
                    let next = details.join("  ·  ");
                    if health.get_untracked() != next {
                        health.set(next);
                    }
                    timer(Duration::from_secs(1)).await;
                }
            });
            text(move || health.get())
        },
    )
}
