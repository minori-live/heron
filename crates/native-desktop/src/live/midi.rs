use super::{Session, runtime, worker::State};
use crate::i18n::message;
use crate::{
    app::{action, dialog},
    audio::AudioSession,
};
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, MidiControlEvent, MidiControlEventKind,
};
use heron_native_ui::{choice, palette};
use heron_project_document::live::*;
use nsh_core::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    time::Duration,
};

pub(super) async fn configure(audio: &AudioSession, ports: &[String]) -> Result<(), String> {
    crate::midi_preferences::subscribe(audio, ports.iter().cloned().collect(), false)
        .await
        .map(|_| ())
}

fn address(event: &MidiControlEvent) -> (MidiMessage, u8, u8) {
    match event.kind {
        MidiControlEventKind::Note { number, value } => (MidiMessage::Note, number, value),
        MidiControlEventKind::ControlChange { number, value } => {
            (MidiMessage::ControlChange, number, value)
        }
    }
}

fn value(
    binding: &MidiBinding,
    v: u8,
    current: f64,
    plugin_range: Option<(f64, f64)>,
    down: &mut BTreeSet<String>,
) -> Option<f64> {
    if binding
        .transform_profile
        .as_ref()
        .is_some_and(|p| p != "linear")
    {
        return None;
    }
    let (min, max) = match &binding.target {
        Field::Channel {
            field: ChannelField::GainDb,
            ..
        } => (-90.0, 12.0),
        Field::Channel {
            field: ChannelField::Pan,
            ..
        } => (-1., 1.),
        Field::PluginParameter { .. } => plugin_range?,
        Field::Channel {
            field: ChannelField::Mute | ChannelField::Solo,
            ..
        } => {
            let pressed = if binding.message == MidiMessage::Note {
                v > 0
            } else {
                v >= 64
            };
            if binding.switch == Some(MidiSwitch::Toggle) {
                if !pressed {
                    down.remove(&binding.id);
                    return None;
                }
                return down
                    .insert(binding.id.clone())
                    .then_some(if current == 0.0 { 1.0 } else { 0.0 });
            }
            return Some(if pressed { 1.0 } else { 0.0 });
        }
        _ => return None,
    };
    match &binding.input {
        MidiInput::Absolute => Some(min + f64::from(v) / 127.0 * (max - min)),
        MidiInput::Note => None,
        MidiInput::Relative(enc) => {
            let delta = match enc {
                RelativeEncoding::One127 => match v {
                    1 => 1,
                    127 => -1,
                    _ => 0,
                },
                RelativeEncoding::TwosComplement => {
                    if v <= 63 {
                        i16::from(v)
                    } else {
                        i16::from(v) - 128
                    }
                }
                RelativeEncoding::BinaryOffset => i16::from(v) - 64,
            };
            (delta != 0).then(|| (current + f64::from(delta) / 127.0 * (max - min)).clamp(min, max))
        }
    }
}

pub(super) fn poll(weak: Weak<Session>) {
    spawn(async move {
        let metadata = Rc::new(std::cell::RefCell::new(BTreeMap::<
            String,
            Vec<heron_dsp_runtime::protocol::PluginParameter>,
        >::new()));
        loop {
            timer(Duration::from_millis(25)).await;
            let Some(s) = weak.upgrade() else { return };
            if s.busy.get_untracked() {
                continue;
            }
            let learn = s.midi_learn.get_untracked();
            if learn.is_none() && !s.owns_device.get() {
                continue;
            }
            let events = s.audio.host.drain_midi_control_events();
            if events.is_empty() {
                continue;
            }
            let metadata = metadata.clone();
            s.run(move |s| async move {
                let state = s.current()?;
                if let Some(target) = learn {
                    let Some(event) = events
                        .iter()
                        .find(|e| state.rig.config.enabled_midi_devices.contains(&e.port_id))
                    else {
                        return Ok(());
                    };
                    let (message, number, _) = address(event);
                    let discrete = matches!(
                        target,
                        Field::Channel {
                            field: ChannelField::Mute | ChannelField::Solo,
                            ..
                        }
                    );
                    if !discrete && message != MidiMessage::ControlChange {
                        return Err("Move a MIDI CC control for this parameter".into());
                    }
                    let id = format!(
                        "{}:{}:{}:{}",
                        event.port_id,
                        event.channel,
                        if message == MidiMessage::Note {
                            "note"
                        } else {
                            "cc"
                        },
                        number
                    );
                    let binding = MidiBinding {
                        id: id.clone(),
                        port_id: event.port_id.clone(),
                        port_name: event.port_name.clone(),
                        channel: event.channel,
                        message: message.clone(),
                        number,
                        input: if message == MidiMessage::Note {
                            MidiInput::Note
                        } else {
                            MidiInput::Absolute
                        },
                        target,
                        switch: discrete.then_some(MidiSwitch::Toggle),
                        transform_profile: (!discrete).then(|| "linear".into()),
                    };
                    let op = s.operation();
                    s.worker()?
                        .with(move |d| {
                            d.edit(
                                state.rig.revision,
                                &op,
                                &[LiveEdit::Rig(RigEdit::SetBinding {
                                    id,
                                    binding: Some(binding),
                                })],
                            )
                        })
                        .await?;
                    configure(&s.audio, &[]).await?;
                    s.midi_learn.set(None);
                    return Ok(());
                }
                let ids = s.active_ids.borrow().clone();
                metadata
                    .borrow_mut()
                    .retain(|handle, _| ids.values().any(|id| id == handle));
                let mut observed = BTreeMap::new();
                for event in events {
                    if !state
                        .rig
                        .config
                        .enabled_midi_devices
                        .contains(&event.port_id)
                    {
                        continue;
                    }
                    let (message, num, v) = address(&event);
                    for b in state.rig.bindings.iter().filter(|b| {
                        b.port_id == event.port_id
                            && b.channel == event.channel
                            && b.message == message
                            && b.number == num
                    }) {
                        let param = if let Field::PluginParameter { id, key } = &b.target {
                            let Some(handle) = ids.get(id) else { continue };
                            if !metadata.borrow().contains_key(handle) {
                                let list = super::parameters::list(&s.audio, handle).await?;
                                metadata.borrow_mut().insert(handle.clone(), list);
                            }
                            let Some(param) = metadata
                                .borrow()
                                .get(handle)
                                .and_then(|p| p.iter().find(|p| p.parameter_key == *key))
                                .map(|p| (p.min_value, p.max_value, p.value))
                            else {
                                continue;
                            };
                            Some(param)
                        } else {
                            None
                        };
                        let current = observed
                            .get(&b.target)
                            .copied()
                            .or_else(|| state.rig.scalar(&b.target).ok())
                            .unwrap_or_else(|| param.map_or(0., |(_, _, v)| v));
                        if let Some(n) = value(
                            b,
                            v,
                            current,
                            param.map(|(min, max, _)| (min, max)),
                            &mut s.midi_down.borrow_mut(),
                        ) {
                            observed.insert(b.target.clone(), n);
                        }
                    }
                }
                let worker = s.worker()?;
                for (field, n) in observed {
                    runtime::preview(&s.audio, &ids, &field, n).await?;
                    worker
                        .with(move |d| d.observe(field, FieldValue::Scalar(n)))
                        .await?;
                }
                Ok(())
            })
        }
    });
}

pub(super) fn panel(s: Rc<Session>, state: &State) -> impl IntoElement + use<> {
    let mut rows = Vec::new();
    if state.running {
        return view().into_element();
    }
    let scanning = signal(false);
    let failed = signal(String::new());
    let owner = crate::tasks::WindowTasks::here();
    let audio = s.audio.clone();
    let ports = s.midi_ports;
    let refresh = move || {
        if scanning.get_untracked() {
            return;
        }
        scanning.set(true);
        failed.set(String::new());
        let audio = audio.clone();
        owner.spawn(async move {
            match audio.request(ControlCommand::MidiInputSnapshot).await {
                Ok(ControlResult::MidiInputSnapshot { midi_input }) => ports.set(midi_input.ports),
                Ok(_) => failed.set(message("Could not read MIDI ports")),
                Err(reason) => failed.set(reason),
            }
            scanning.set(false);
        });
    };
    refresh();
    rows.push(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                text(message("MIDI inputs"))
                    .flex_1()
                    .min_w(px(110.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.)),
            )
            .child(
                dialog::secondary("Refresh MIDI ports", refresh).disabled(move || scanning.get()),
            )
            .into_element(),
    );
    let config = state.rig.config.clone();
    let instruments: Vec<_> = state
        .rig
        .channels
        .iter()
        .filter(|c| c.kind == ChannelKind::Instrument)
        .cloned()
        .collect();
    let midi = s.clone();
    rows.push(
        dynamic(move || {
            let choices = midi
                .midi_ports
                .get()
                .into_iter()
                .map(|p| {
                    let enabled = config.enabled_midi_devices.contains(&p.id);
                    let mut row = view().flex_row().flex_wrap().gap_2().items_center();
                    let s = midi.clone();
                    let config = config.clone();
                    let id = p.id.clone();
                    row = row.child(action(
                        if enabled {
                            format!("✓ {}", p.name)
                        } else {
                            p.name.clone()
                        },
                        move || {
                            let mut config = config.clone();
                            if enabled {
                                config.enabled_midi_devices.retain(|port| port != &id)
                            } else {
                                config.enabled_midi_devices.push(id.clone())
                            }
                            s.edit(vec![LiveEdit::Rig(RigEdit::Configure(config))])
                        },
                    ));
                    if enabled {
                        for instrument in &instruments {
                            let channel = instrument.id.clone();
                            let s = midi.clone();
                            let r = MidiRoute {
                                port_id: p.id.clone(),
                                port_name: p.name.clone(),
                                channel: None,
                            };
                            row = row.child(action(
                                message("Monitor on {channel}")
                                    .replace("{channel}", &instrument.name),
                                move || {
                                    s.edit(vec![LiveEdit::Rig(RigEdit::SetMidiRoute {
                                        channel: channel.clone(),
                                        route: Some(r.clone()),
                                    })])
                                },
                            ));
                        }
                    }
                    row
                })
                .collect::<Vec<_>>();
            let empty = choices.is_empty() && !scanning.get();
            view().gap_2().child(choices).child(empty.then(|| {
                text(if failed.with(String::is_empty) {
                    message("No MIDI devices found")
                } else {
                    failed.get()
                })
                .text_size(px(12.))
                .text_color(rgb(palette().muted))
            }))
        })
        .into_element(),
    );
    for (ch, route) in &state.rig.midi {
        let edit = s.clone();
        let channel = ch.clone();
        let mut options = vec![("0".to_owned(), message("All channels"))];
        options.extend((1..=16).map(|n| (n.to_string(), n.to_string())));
        let current = route.channel.map_or(0, |channel| channel + 1);
        let selected = route.clone();
        let title = format!(
            "{} · {}",
            super::labels::channel(&state.rig, ch),
            route.port_name
        );
        rows.push(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    text(title.clone())
                        .min_w(px(110.))
                        .flex_1()
                        .text_size(px(13.))
                        .truncate(),
                )
                .child(view().w(px(156.)).child(choice(
                    title,
                    options,
                    current.to_string(),
                    move |key| {
                        let Ok(number) = key.parse::<u8>() else {
                            return;
                        };
                        let mut updated = selected.clone();
                        updated.channel = number.checked_sub(1);
                        edit.edit(vec![LiveEdit::Rig(RigEdit::SetMidiRoute {
                            channel: channel.clone(),
                            route: Some(updated),
                        })])
                    },
                )))
                .into_element(),
        );
        let id = ch.clone();
        let s = s.clone();
        rows.push(
            action(
                message("Disconnect {route}").replace(
                    "{route}",
                    &format!(
                        "{} → {}",
                        route.port_name,
                        super::labels::channel(&state.rig, ch)
                    ),
                ),
                move || {
                    s.edit(vec![LiveEdit::Rig(RigEdit::SetMidiRoute {
                        channel: id.clone(),
                        route: None,
                    })])
                },
            )
            .into_element(),
        );
    }
    if !state.rig.config.enabled_midi_devices.is_empty() {
        for c in &state.rig.channels {
            let actions = [
                ("Learn gain", ChannelField::GainDb),
                ("Learn pan", ChannelField::Pan),
                ("Learn mute", ChannelField::Mute),
                ("Learn solo", ChannelField::Solo),
            ]
            .into_iter()
            .map(|(name, field)| {
                let s = s.clone();
                let field = Field::Channel {
                    id: c.id.clone(),
                    field,
                };
                action(name, move || {
                    let field = field.clone();
                    s.run(move |s| async move {
                        configure(&s.audio, &s.current()?.rig.config.enabled_midi_devices).await?;
                        let _ = s.audio.host.drain_midi_control_events();
                        s.midi_learn.set(Some(field));
                        Ok(())
                    })
                })
            })
            .collect::<Vec<_>>();
            rows.push(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.))
                    .items_center()
                    .child(
                        text(c.name.clone())
                            .flex_1()
                            .min_w(px(100.))
                            .truncate()
                            .text_size(px(13.)),
                    )
                    .child(actions)
                    .into_element(),
            );
        }
    }
    for b in &state.rig.bindings {
        let mut modes = view().flex_row().app_class("flex-wrap").gap_1();
        if b.switch.is_some() {
            for (label, mode) in [
                ("Toggle", MidiSwitch::Toggle),
                ("Absolute", MidiSwitch::Absolute),
            ] {
                let mut next = b.clone();
                let active = b.switch.as_ref() == Some(&mode);
                next.switch = Some(mode);
                let edit = s.clone();
                modes = modes.child(action(
                    format!("{}{}", if active { "✓ " } else { "" }, message(label)),
                    move || {
                        edit.edit(vec![LiveEdit::Rig(RigEdit::SetBinding {
                            id: next.id.clone(),
                            binding: Some(next.clone()),
                        })])
                    },
                ));
            }
        } else if b.message == MidiMessage::ControlChange {
            for (label, mode) in [
                ("Absolute", MidiInput::Absolute),
                ("1 / 127", MidiInput::Relative(RelativeEncoding::One127)),
                (
                    "Two’s complement",
                    MidiInput::Relative(RelativeEncoding::TwosComplement),
                ),
                (
                    "Binary offset",
                    MidiInput::Relative(RelativeEncoding::BinaryOffset),
                ),
            ] {
                let mut next = b.clone();
                let active = b.input == mode;
                next.input = mode;
                let edit = s.clone();
                modes = modes.child(action(
                    format!("{}{}", if active { "✓ " } else { "" }, message(label)),
                    move || {
                        edit.edit(vec![LiveEdit::Rig(RigEdit::SetBinding {
                            id: next.id.clone(),
                            binding: Some(next.clone()),
                        })])
                    },
                ));
            }
        }
        rows.push(
            view()
                .gap_1()
                .child(text(super::labels::field(&state.rig, &b.target)).text_xs())
                .child(modes)
                .into_element(),
        );
        let id = b.id.clone();
        let s = s.clone();
        rows.push(
            action(
                message("Remove {binding}").replace(
                    "{binding}",
                    &format!(
                        "{} · {} {} → {}",
                        b.port_name,
                        message(match b.message {
                            MidiMessage::Note => "Note",
                            MidiMessage::ControlChange => "CC",
                        }),
                        b.number,
                        super::labels::field(&state.rig, &b.target)
                    ),
                ),
                move || {
                    s.edit(vec![LiveEdit::Rig(RigEdit::SetBinding {
                        id: id.clone(),
                        binding: None,
                    })])
                },
            )
            .into_element(),
        );
    }
    rows.push(
        dynamic(move || {
            s.midi_learn.get().map(|_| {
                let s = s.clone();
                action("Waiting for MIDI · cancel", move || {
                    s.run(|s| async move {
                        configure(&s.audio, &[]).await?;
                        s.midi_learn.set(None);
                        Ok(())
                    })
                })
            })
        })
        .into_element(),
    );
    view().gap(px(12.)).child(rows).into_element()
}
