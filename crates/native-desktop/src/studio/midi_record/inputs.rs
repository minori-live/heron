use super::*;
use heron_dsp_runtime::protocol::MidiInputPort;
use heron_project_document::MidiTrackInput;

pub(super) fn panel(s: Rc<Session>, state: &Snapshot) -> impl IntoElement + use<> {
    let instruments: Vec<_> = state
        .channels
        .iter()
        .filter(|c| {
            c.kind == "instrument" && !state.freezes.iter().any(|f| f.source.channel == c.id)
        })
        .map(|c| {
            (
                c.id.clone(),
                state.midi_inputs.get(&c.id).cloned().unwrap_or_default(),
            )
        })
        .collect();
    let ports = signal(None::<Vec<MidiInputPort>>);
    let choose_channel = signal(false);
    dynamic(move || {
        let id = s.selected.get();
        let (_, input) = instruments.iter().find(|(track, _)| *track == id)?;
        let arm = s.clone();
        let selected = id.clone();
        let armed = MidiTrackInput {
            armed: !input.armed,
            ..input.clone()
        };
        let start = s.clone();
        let stop = s.clone();
        let config = s.clone();
        let active = !s.midi_capture.get().is_empty();
        let mut panel = view().gap_1().child(
            view()
                .flex_row()
                .gap_2()
                .child(action(
                    if input.armed {
                        "✓ Arm MIDI track"
                    } else {
                        "Arm MIDI track"
                    },
                    move || arm.edit(Edit::MidiInput(selected.clone(), armed.clone())),
                ))
                .child(if active {
                    action("Stop MIDI recording", move || stop.stop_armed()).into_element()
                } else {
                    action("Record MIDI", move || start.start_armed()).into_element()
                })
                .child(action(
                    formatted(
                        "MIDI input · {port}",
                        &[(
                            "port",
                            input
                                .port_name
                                .clone()
                                .or_else(|| input.port_id.clone())
                                .unwrap_or_else(|| message("All inputs")),
                        )],
                    ),
                    move || {
                        if ports.get_untracked().is_some() {
                            ports.set(None);
                            return;
                        }
                        let s = config.clone();
                        s.tasks.spawn(async move {
                            match s.audio.request(ControlCommand::MidiInputSnapshot).await {
                                Ok(ControlResult::MidiInputSnapshot { midi_input }) => {
                                    ports.set(Some(midi_input.ports))
                                }
                                Ok(_) => s.status.set(message("Could not read MIDI ports")),
                                Err(e) => s.status.set(e),
                            }
                        });
                    },
                ))
                .child(action(
                    formatted(
                        "MIDI channel · {channel}",
                        &[(
                            "channel",
                            input
                                .channel
                                .map(|n| (n + 1).to_string())
                                .unwrap_or_else(|| message("All channels")),
                        )],
                    ),
                    move || choose_channel.set(!choose_channel.get_untracked()),
                )),
        );
        if let Some(choices) = ports.get() {
            let editor = s.clone();
            let track = id.clone();
            let all = MidiTrackInput {
                port_id: None,
                port_name: None,
                ..input.clone()
            };
            let mut row = view()
                .flex_row()
                .gap_1()
                .child(action("All inputs", move || {
                    ports.set(None);
                    editor.edit(Edit::MidiInput(track.clone(), all.clone()));
                }));
            for port in choices {
                let editor = s.clone();
                let track = id.clone();
                let routed = MidiTrackInput {
                    port_id: Some(port.id),
                    port_name: Some(port.name.clone()),
                    ..input.clone()
                };
                row = row.child(action(port.name, move || {
                    ports.set(None);
                    editor.edit(Edit::MidiInput(track.clone(), routed.clone()));
                }));
            }
            panel = panel.child(row);
        }
        if choose_channel.get() {
            let editor = s.clone();
            let track = id.clone();
            let all = MidiTrackInput {
                channel: None,
                ..input.clone()
            };
            panel = panel.child(action("All channels", move || {
                choose_channel.set(false);
                editor.edit(Edit::MidiInput(track.clone(), all.clone()));
            }));
            for first in [0, 8] {
                let mut row = view().flex_row().gap_1();
                for n in first..first + 8 {
                    let editor = s.clone();
                    let track = id.clone();
                    let routed = MidiTrackInput {
                        channel: Some(n),
                        ..input.clone()
                    };
                    row = row.child(action((n + 1).to_string(), move || {
                        choose_channel.set(false);
                        editor.edit(Edit::MidiInput(track.clone(), routed.clone()));
                    }));
                }
                panel = panel.child(row);
            }
        }
        Some(panel)
    })
}
