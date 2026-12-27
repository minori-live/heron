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

pub(crate) fn panel(audio: Arc<AudioSession>, status: Signal<String>) -> impl IntoElement {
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
            let mut offsets = view().gap_2();
            if state.ports.is_empty() {
                offsets = offsets.child(text(message("No MIDI input ports")).text_size(px(9.)));
            }
            for port in &state.ports {
                let id = port.id.clone();
                let update = update.clone();
                let value = current.input_offsets_ms.get(&id).copied().unwrap_or_default();
                offsets = offsets.child(offset(port.name.clone(), value, status, move |ms| {
                    let mut p = prefs.get_untracked();
                    p.input_offsets_ms.insert(id.clone(), ms);
                    update(p);
                }));
            }
            let toggle = update.clone();
            let follow = crate::app::action(
                if current.enabled { "Disable MIDI clock" } else { "Enable MIDI clock" },
                move || {
                    let mut p = prefs.get_untracked();
                    p.enabled = !p.enabled;
                    toggle(p)
                },
            );
            let choices = state.ports.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
            let apply = update.clone();
            let source = crate::app::settings_choice(
                false,
                message("Clock source"),
                choices,
                current.source_port_id.clone().unwrap_or_default(),
                move |id| {
                    let mut p = prefs.get_untracked();
                    p.source_port_name = state.ports.iter().find(|s| s.id == id).map(|s| s.name.clone());
                    p.source_port_id = Some(id);
                    apply(p)
                },
            );
            let sync = format!("{} · {:.2} BPM",state.sync.state,state.sync.effective_bpm.unwrap_or(0.));
            let clock = view().gap(px(9.)).child(follow).child(source).child(text(sync).text_size(px(9.)));
            let clock_section = crate::app::form_row(
                "External clock",
                "Play and Record wait for Start or Continue. Clock loss freewheels for 500 ms, then pauses.",
                clock,
            );
            let offsets_section = crate::app::form_row(
                "Input offsets",
                "Apply a signed per-port correction before MIDI events are mapped to project frames and ticks.",
                offsets,
            );
            Some(view().child(clock_section).child(offsets_section))
        }))
}

fn offset(
    name: String,
    ms: f64,
    status: Signal<String>,
    apply: impl Fn(f64) + 'static,
) -> impl IntoElement {
    let value = signal(ms.to_string());
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(name).flex_1().text_size(px(9.)))
        .child(
            input()
                .w(px(78.))
                .h(px(32.))
                .px(px(9.))
                .rounded(px(6.))
                .text_size(px(9.))
                .bg(|| rgb(heron_native_ui::palette().daw_hover))
                .label(message("Input offset (ms)"))
                .value(value)
                .on_change(move |s: &str| value.set(s.into())),
        )
        .child(crate::app::action("Apply", move || {
            match value.get_untracked().parse::<f64>() {
                Ok(ms) if ms.is_finite() && ms.abs() <= 500. => apply(ms),
                _ => status.set(message("Invalid MIDI offset")),
            }
        }))
}

pub(crate) fn notation(status: Signal<String>) -> impl IntoElement {
    let value = signal(Storage::get_item("midi-center-c").unwrap_or_else(|| "roland-c4".into()));
    let options = [
        (
            "yamaha-c3",
            "Yamaha (C3)",
            "Middle C is labeled C3, matching Yamaha keyboards and many Japanese products.",
            heron_native_ui::icons::Icon::Keyboard,
        ),
        (
            "roland-c4",
            "Roland (C4)",
            "Middle C is labeled C4, matching Roland gear and scientific pitch notation.",
            heron_native_ui::icons::Icon::EighthNote,
        ),
    ];
    let cards = options.map(|(id, label, description, icon)| {
        view()
            .flex_row()
            .style_with(|s| {
                if window().width.0 >= 1120. {
                    s.flex_1()
                } else {
                    s
                }
            })
            .child(heron_native_ui::option_card(
                move || message(label),
                move || message(description),
                icon,
                move || value.get() == id,
                None,
                move || match Storage::set_item("midi-center-c", id) {
                    Ok(()) => value.set(id.into()),
                    Err(e) => status.set(e.to_string()),
                },
            ))
    });
    crate::app::form_row(
        "Center C",
        "Pick the manufacturer octave standard used for middle C (MIDI note 60).",
        view()
            .gap(px(9.))
            .style_with(|s| {
                if window().width.0 >= 1120. {
                    s.flex_row()
                } else {
                    s
                }
            })
            .child(cards.into_iter().collect::<Vec<_>>()),
    )
}
