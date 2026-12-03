use super::Session;
use crate::i18n::formatted;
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
                .text_xs()
                .text_color(|| rgb(heron_native_ui::palette().warning))
                .style_with(move |v| {
                    if health.get().is_empty() {
                        v.hidden()
                    } else {
                        v.px(px(8.))
                    }
                })
        },
    )
}
