use crate::{audio::AudioSession, i18n::message};
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, MidiInputSnapshot, MidiSyncPreferences,
};
use nsh_core::{element::input, prelude::*, storage::Storage};
use std::{collections::BTreeSet, sync::Arc};

const KEY: &str = "midi-clock-and-input-timing";
fn saved() -> MidiSyncPreferences {
    Storage::get_item(KEY)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| MidiSyncPreferences {
            enabled: false,
            source_port_id: None,
            source_port_name: None,
            input_offsets_ms: Default::default(),
            control_port_ids: Default::default(),
            capture_all_controls: false,
        })
}

async fn configure(
    audio: &AudioSession,
    change: impl FnOnce(&mut MidiSyncPreferences),
    persist: bool,
) -> Result<MidiInputSnapshot, String> {
    let mut current = audio.midi_config.lock().await;
    let mut next = current.clone().unwrap_or_else(saved);
    change(&mut next);
    match audio
        .request(ControlCommand::ConfigureMidiInput {
            preferences: next.clone(),
        })
        .await?
    {
        ControlResult::MidiInputSnapshot { midi_input } => {
            *current = Some(next.clone());
            if persist {
                next.control_port_ids.clear();
                next.capture_all_controls = false;
                Storage::set_item(
                    KEY,
                    &serde_json::to_string(&next).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(midi_input)
        }
        _ => Err(message("Could not configure MIDI input")),
    }
}

pub(crate) async fn subscribe(
    audio: &AudioSession,
    ports: BTreeSet<String>,
    all: bool,
) -> Result<MidiInputSnapshot, String> {
    configure(
        audio,
        |p| {
            p.control_port_ids = ports;
            p.capture_all_controls = all
        },
        false,
    )
    .await
}

pub(crate) fn panel(
    audio: Arc<AudioSession>,
    offsets: bool,
    status: Signal<String>,
) -> impl IntoElement {
    let snap = signal(None::<MidiInputSnapshot>);
    let tasks = crate::tasks::WindowTasks::here();
    let prefs = signal(saved());
    let running = signal(false);
    let update_audio = audio.clone();
    let update = std::rc::Rc::new(move |value: MidiSyncPreferences| {
        if running.get_untracked() {
            return;
        }
        running.set(true);
        let a = update_audio.clone();
        tasks.spawn(async move {
            match configure(
                &a,
                |p| {
                    p.enabled = value.enabled;
                    p.source_port_id = value.source_port_id;
                    p.source_port_name = value.source_port_name;
                    p.input_offsets_ms = value.input_offsets_ms;
                },
                true,
            )
            .await
            {
                Ok(result) => {
                    snap.set(Some(result));
                    prefs.set(saved());
                }
                Err(e) => status.set(e),
            }
            running.set(false);
        });
    });
    let refresh = move || {
        let a = audio.clone();
        tasks.spawn(async move {
            match a.request(ControlCommand::MidiInputSnapshot).await {
                Ok(ControlResult::MidiInputSnapshot { midi_input }) => snap.set(Some(midi_input)),
                Err(e) => status.set(e),
                _ => {}
            }
        });
    };
    refresh();
    view()
        .gap(px(12.))
        .disabled(move || running.get())
        .child(crate::app::action("Refresh MIDI ports", refresh))
        .child(dynamic(move || {
            let state = snap.get()?;
            let current = prefs.get();
            let mut list = view().gap_2();
            if offsets {
                if state.ports.is_empty() {
                    list = list.child(text(message("No MIDI inputs")));
                }
                for port in state.ports {
                    let name = port.name.clone();
                    let value = signal(
                        current
                            .input_offsets_ms
                            .get(&port.id)
                            .unwrap_or(&0.)
                            .to_string(),
                    );
                    let update = update.clone();
                    list = list.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(text(name).flex_1())
                            .child(
                                input()
                                    .w(px(78.))
                                    .label(message("Input offset (ms)"))
                                    .value(value)
                                    .on_change(move |s: &str| value.set(s.into())),
                            )
                            .child(crate::app::action("Apply", move || {
                                let Ok(ms) = value.get_untracked().parse::<f64>() else {
                                    return;
                                };
                                if !ms.is_finite() || ms.abs() > 500. {
                                    status.set(message("Invalid MIDI offset"));
                                    return;
                                }
                                let mut p = prefs.get_untracked();
                                p.input_offsets_ms.insert(port.id.clone(), ms);
                                update(p)
                            })),
                    );
                }
            } else {
                let toggle = update.clone();
                list = list.child(crate::app::action(
                    if current.enabled {
                        "Disable MIDI clock"
                    } else {
                        "Enable MIDI clock"
                    },
                    move || {
                        let mut p = prefs.get_untracked();
                        p.enabled = !p.enabled;
                        toggle(p)
                    },
                ));
                let choices = state
                    .ports
                    .iter()
                    .map(|p| (p.id.clone(), p.name.clone()))
                    .collect();
                let apply = update.clone();
                list = list
                    .child(heron_native_ui::choice(
                        message("Clock source"),
                        choices,
                        current.source_port_id.clone().unwrap_or_default(),
                        move |id| {
                            let mut p = prefs.get_untracked();
                            p.source_port_name = state
                                .ports
                                .iter()
                                .find(|s| s.id == id)
                                .map(|s| s.name.clone());
                            p.source_port_id = Some(id);
                            apply(p)
                        },
                    ))
                    .child(
                        text(format!(
                            "{} · {:.2} BPM",
                            state.sync.state,
                            state.sync.effective_bpm.unwrap_or(0.)
                        ))
                        .text_size(px(12.)),
                    );
            }
            Some(list)
        }))
}
pub(crate) fn notation(status: Signal<String>) -> impl IntoElement {
    let value = signal(Storage::get_item("midi-center-c").unwrap_or_else(|| "roland-c4".into()));
    view()
        .gap_2()
        .child(text(|| message("Center C")).font_weight(FontWeight::SEMIBOLD))
        .child(
            text(|| {
                message("Pick the manufacturer octave standard used for middle C (MIDI note 60).")
            })
            .text_size(px(12.)),
        )
        .child(dynamic(move || {
            heron_native_ui::choice(
                message("Center C standard"),
                [("yamaha-c3", "Yamaha (C3)"), ("roland-c4", "Roland (C4)")]
                    .map(|(k, v)| (k.into(), message(v)))
                    .to_vec(),
                value.get(),
                move |v| match Storage::set_item("midi-center-c", &v) {
                    Ok(()) => value.set(v),
                    Err(e) => status.set(e.to_string()),
                },
            )
        }))
}
