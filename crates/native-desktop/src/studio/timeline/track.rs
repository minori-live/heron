use super::{Edit, Session, Snapshot};
use crate::i18n::message;
use heron_audio_host::runtime::embedded::EmbeddedAudioHost;
use heron_dsp_runtime::protocol::{ParameterCommand, ParameterGesture, ParameterTargetKind};
use heron_native_ui::{motion, palette, strip};
use heron_project_document::Channel;
use nsh_base::{SliderValue, slider};
use nsh_core::prelude::*;
use std::rc::Rc;

pub(super) fn header(
    session: Rc<Session>,
    state: &Snapshot,
    ch: &Channel,
    number: usize,
    targets: super::Targets,
) -> impl IntoElement + use<> {
    let h = targets[number - 1].2;
    let viewport = session.viewport;
    let resize_id = ch.id.clone();
    let reset_id = ch.id.clone();
    let p = palette();
    // Keep selection changes local to the paint bindings. Rebuilding the entire
    // timeline here would dispose an opening menu on an unselected track.
    let selection = session.selected;
    let key = ch.id.clone();
    let selected = move || selection.with(|id| id == &key);
    let highlight = selected.clone();
    let tint =
        state
            .mixer_settings
            .colors
            .get(&ch.id)
            .copied()
            .unwrap_or(if ch.kind == "instrument" {
                0x73d6a2
            } else {
                0x4f8cff
            });
    let id = ch.id.clone();
    let select = session.clone();
    let rename = signal(false);
    let header_focused = signal(false);
    let name = ch.name.clone();
    let naming = session.clone();
    let name_id = id.clone();
    let freeze_visible = viewport.show_freeze.get() && id != "metronome";
    let mut row = view()
        .flex_row()
        .gap(px(2.))
        .items_center()
        .w(px(if freeze_visible { 93. } else { 74. }))
        .flex_shrink_0();
    let input = state.inputs.get(&id).cloned().unwrap_or_default();
    let midi = state.midi_input(&id);
    let audio = ch.kind == "audio";
    let mut flags = vec![
        ("M", "Mute", ch.muted, p.mute),
        ("S", "Solo", ch.soloed, p.warning),
    ];
    if audio {
        flags.push(("R", "Record enable", input.armed, p.record));
        flags.push(("I", "Input monitoring", input.monitoring, p.input));
    } else if ch.kind == "instrument" && ch.id != "metronome" {
        flags.push(("R", "Record enable", midi.armed, p.record));
        flags.push(("I", "Input monitoring", midi.monitoring, p.input));
    }
    for (symbol, label, on, color) in flags {
        let s = session.clone();
        let key = id.clone();
        let input = input.clone();
        let midi = midi.clone();
        row = row.child(
            strip::track_state_button(
                format!("{} · {}", message(label), ch.name),
                symbol,
                on,
                color,
            )
            .on_press(move || {
                let command = match symbol {
                    "R" if audio => {
                        let mut v = input.clone();
                        v.armed = !on;
                        Edit::Input(key.clone(), v)
                    }
                    "R" => {
                        let mut v = midi.clone();
                        v.armed = !on;
                        Edit::MidiInput(key.clone(), v)
                    }
                    "I" if audio => {
                        let mut v = input.clone();
                        v.monitoring = !on;
                        Edit::Input(key.clone(), v)
                    }
                    "I" => {
                        let mut v = midi.clone();
                        v.monitoring = !on;
                        Edit::MidiInput(key.clone(), v)
                    }
                    "M" => Edit::Muted {
                        id: key.clone(),
                        enabled: !on,
                    },
                    _ => Edit::Soloed {
                        id: key.clone(),
                        enabled: !on,
                    },
                };
                s.edit(command);
            }),
        );
    }
    let frozen = state.freezes.iter().find(|f| f.source.channel == id);
    let freezable = state.clips.iter().any(|c| c.placement.channel_id == id)
        || state.musical.midi_clips.iter().any(|c| c.channel_id == id);
    let is_frozen = frozen.is_some();
    let freeze = session.clone();
    let freeze_id = id.clone();
    if freeze_visible {
        row = row.child(
            strip::track_state_button(
                format!("{} · {}", message("Freeze track"), ch.name),
                "❄",
                is_frozen,
                p.action,
            )
            .disabled(!is_frozen && !freezable)
            .on_press(move || {
                freeze.selected.set(freeze_id.clone());
                if is_frozen {
                    freeze.edit(Edit::Unfreeze(freeze_id.clone()))
                } else {
                    freeze.freeze_job.start(
                        freeze.clone(),
                        freeze_id.clone(),
                        viewport.freeze_mode(&freeze_id),
                    )
                }
            }),
        );
    }
    let id_for_press = id.clone();
    let id_for_name = id.clone();
    let fader = level(session.clone(), ch, false);
    let reorder = session.clone();
    let move_id = id.clone();
    let keyboard = session.clone();
    let kid = id.clone();
    let instrument = ch.kind == "instrument";
    let count = state.timeline_tracks().len();
    let pan = level(session.clone(), ch, true);
    let header = view()
        .relative()
        .label(format!("{} · {}", message("Track"), ch.name))
        .overflow_hidden()
        .w(px(super::rail()))
        .h(px(h))
        .flex_shrink_0()
        .cursor(Cursor::Grab)
        .style_with(motion::fast)
        .active(|s| s.cursor(Cursor::Grabbing))
        .app_class("focus-visible:outline-2")
        .bg(move || {
            rgb(if selected() {
                p.track_selected
            } else {
                p.track_header
            })
        })
        .justify_center()
        .border_r_1()
        .border_r_color(rgb(p.border))
        .border_b_1()
        .border_b_color(rgb(p.border))
        .px(px(8.))
        .gap(px(1.))
        .on_press(move || {
            select.focus_arrangement();
            select.selected.set(id_for_press.clone());
        })
        .focusable(true)
        .on_focus(move || header_focused.set(true))
        .on_blur(move || header_focused.set(false))
        .on_pan_end(move |e: &PanEvent| {
            if !e.cancelled {
                let index = super::row_after_drag(&targets, number - 1, e.translation.y.0)
                    .unwrap_or(if e.translation.y.0 < 0. { 0 } else { count - 1 });
                if index != number - 1 {
                    reorder.edit(Edit::MoveTrack(move_id.clone(), index));
                }
            }
        })
        .on_key_down(move |e: &KeyEvent| {
            // Enter on a name editor or a track button also bubbles here.
            if !header_focused.get_untracked() {
                return;
            }
            let key = e.key.as_ref();
            if e.modifiers.alt && matches!(key, "ArrowUp" | "ArrowDown") {
                let dst = (number - 1)
                    .saturating_add_signed(if key == "ArrowUp" { -1 } else { 1 })
                    .min(count - 1);
                if dst != number - 1 {
                    keyboard.edit(Edit::MoveTrack(kid.clone(), dst));
                }
            } else if key == "Enter" && instrument {
                let Some(st) = keyboard.state.get_untracked() else {
                    return;
                };
                let Ok(map) = heron_dsp_runtime::tempo::TempoMap::new(
                    st.musical.tempo_events,
                    st.musical.time_signature_events,
                ) else {
                    return;
                };
                let tick = super::musical_playhead(&keyboard, &map).unwrap_or_default();
                keyboard.edit(Edit::NewMidiClip {
                    channel: kid.clone(),
                    start: tick,
                    length: super::bar_length(&map, tick),
                });
            }
        })
        .child(
            view()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(3.))
                .bg(move || {
                    rgb(if highlight() {
                        p.action
                    } else {
                        p.track_header
                    })
                }),
        )
        .child(
            view()
                .absolute()
                .left(px(8.))
                .top(px((h - 38.) / 2.))
                .h(px(38.))
                .w(px(3.))
                .rounded(px(2.))
                .bg(rgb(tint)),
        )
        .child(
            view()
                .flex_row()
                .pl(px(9.))
                .items_center()
                .gap(px(6.))
                .child(
                    text(format!("{number:02}"))
                        .w(px(20.))
                        .font_family("Cascadia Mono")
                        .text_size(px(10.))
                        .text_color(rgb(p.subtle)),
                )
                .child(dynamic(move || {
                    let name = name.clone();
                    let naming = naming.clone();
                    let id = name_id.clone();
                    let select_id = id_for_name.clone();
                    if rename.get() {
                        strip::inline_editor(name, rename, move |v| {
                            naming.edit(Edit::RenameChannel(id.clone(), v.into()));
                        })
                        .flex_1()
                        .h(px(22.))
                        .label(message("Track name"))
                        .into_element()
                    } else {
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .cursor(Cursor::Text)
                            .style_with(motion::fast)
                            .hover(|s| s.bg(rgba(0xffffff0d)))
                            .rounded(px(3.))
                            .on_press(move |e: &PressEvent| {
                                naming.focus_arrangement();
                                selection.set(select_id.clone());
                                if e.clicks >= 2 {
                                    rename.set(true);
                                }
                            })
                            .child(
                                text(name)
                                    .truncate()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .into_element()
                    }
                })),
        )
        .child(
            view()
                .h(px(23.))
                .pl(px(9.))
                .gap(px(2.))
                .flex_row()
                .items_center()
                .child(row)
                .child(fader)
                .child(pan),
        )
        .child(
            view()
                .absolute()
                .bottom(px(0.))
                .left(px(0.))
                .right(px(0.))
                .h(px(5.))
                .label(message("Track height"))
                .cursor(Cursor::RowResize)
                .focusable(true)
                .style_with(motion::fast)
                .hover(move |s| s.bg(rgba((p.action << 8) | 92)))
                .focus_visible(move |s| s.bg(rgb(p.focus)))
                .active(move |s| s.bg(rgb(p.action)))
                .on_key_down({
                    let key = resize_id.clone();
                    move |e: &KeyEvent| {
                        let scale = h / viewport.height.get_untracked();
                        match e.key.as_ref() {
                            "ArrowUp" => viewport.scale_track(&key, scale - 0.25),
                            "ArrowDown" => viewport.scale_track(&key, scale + 0.25),
                            "Home" => viewport.scale_track(&key, 0.5),
                            "End" => viewport.scale_track(&key, 4.),
                            _ => (),
                        }
                    }
                })
                .on_pan_end(move |e: &PanEvent| {
                    if !e.cancelled {
                        viewport.scale_track(
                            &resize_id,
                            (h + e.translation.y.0) / viewport.height.get_untracked(),
                        );
                    }
                })
                .on_press(move |e: &PressEvent| {
                    if e.clicks >= 2 {
                        viewport.scale_track(&reset_id, 1.);
                    }
                }),
        );
    super::context::track(header, &session, ch, rename, frozen.map(|f| f.source.mode))
}

fn level(session: Rc<Session>, ch: &Channel, pan: bool) -> AnyElement {
    let p = palette();
    let (value, min, max) = if pan {
        (ch.pan, -1., 1.)
    } else {
        (ch.gain_db, -90., 12.)
    };
    let id = ch.id.clone();
    let name = format!(
        "{} · {}",
        message(if pan { "Pan" } else { "Gain" }),
        ch.name
    );
    let preview = session.clone();
    let handle = EmbeddedAudioHost::mixer_channel_handle(&id);
    let listen = move |n: f64| {
        if preview.deployed.get() {
            let host = &preview.audio.host;
            host.enqueue_parameter(ParameterCommand {
                session_epoch: host.session_epoch(),
                sequence: host.next_parameter_sequence(),
                target_kind: ParameterTargetKind::MixerChannel,
                runtime_handle: handle,
                parameter_token: if pan {
                    1
                } else {
                    heron_dsp_runtime::protocol::CHANNEL_GAIN_FULL_RANGE_TOKEN
                },
                target_generation: 1,
                value: ((n - min) / (max - min)).clamp(0., 1.),
                gesture: ParameterGesture::Perform,
            });
        }
    };
    let commit = move |n: f64| {
        if n != value {
            session.edit(if pan {
                Edit::Pan {
                    id: id.clone(),
                    pan: n,
                }
            } else {
                Edit::Gain {
                    id: id.clone(),
                    gain_db: n,
                }
            })
        }
    };
    if pan {
        return heron_native_ui::strip::compact_pan(name, value, listen, commit).into_element();
    }
    let current = signal(value);
    slider()
        .flex_1()
        .min_w(px(0.))
        .h(px(17.))
        .cursor(Cursor::ColResize)
        .style_with(motion::fast)
        .hover(|s| s.bg(rgba(0xffffff0c)))
        .focus_within(move |s| s.bg(rgba((p.focus << 8) | 36)))
        .tooltip(heron_native_ui::feedback::tip(text(move || {
            format!("{:+.1} dB", current.get())
        })))
        .min(min)
        .max(max)
        .step(0.1)
        .accessibility_label(name)
        .value(move || Some(SliderValue::Single(current.get())))
        .track_class(format!("h-[3px] rounded-full bg-[#{:06x}]", p.strong))
        .range_class(format!("h-[3px] bg-[#{:06x}]", p.action))
        .thumb_class(format!(
            "w-[5px] h-[10px] rounded-[1px] border bg-[#{:06x}] border-[#{:06x}]",
            p.raised, p.border
        ))
        .on_change(move |v: &SliderValue| {
            if let SliderValue::Single(n) = v {
                current.set(*n);
                listen(*n)
            }
        })
        .on_change_end(move |v: &SliderValue| {
            if let SliderValue::Single(n) = v {
                commit(*n)
            }
        })
        .into_element()
}
