use super::*;
use heron_project_document::{MidiTrackInput, TrackInput};

fn input_label(input: &TrackInput) -> String {
    if let Some(app) = &input.application {
        return app.executable_name.clone();
    }
    if input.stereo {
        format!("IN {}–{}", input.first, input.first + 1)
    } else {
        format!("IN {}", input.first)
    }
}

pub(super) fn slot(s: Rc<Session>, state: &Snapshot, ch: &Channel) -> AnyElement {
    if ch.kind == "instrument" {
        return plugins::input_slot(s, state, &ch.id);
    }
    if let Some(lane) = ch.input_bus {
        let label = super::route_label(state, &format!("bus:{lane}"), ch.bus_stereo);
        let choices = super::routes::aux_inputs(state, &ch.id);
        let id = ch.id.clone();
        return surface::menu_slot(label, move || {
            let s = s.clone();
            let id = id.clone();
            choices.menu(move |target, stereo| {
                if let Some(lane) = heron_project_document::bus_lane(&target) {
                    s.edit(Edit::AuxInput(id.clone(), lane, stereo))
                }
            })
        })
        .into_element();
    }
    if ch.kind != "audio" {
        let label = ch
            .input_bus
            .map(|bus| format!("BUS {bus}–{}", bus + 1))
            .unwrap_or_else(|| {
                message(if ch.kind == "master" {
                    "GLOBAL"
                } else {
                    "MIX BUS"
                })
            });
        return surface::indicator(label).into_element();
    }
    let input = state.inputs.get(&ch.id).cloned().unwrap_or_default();
    let label = input_label(&input);
    let id = ch.id.clone();
    let session = s.clone();
    let format_id = id.clone();
    let mut switched = input.clone();
    switched.stereo = !input.stereo;
    if switched.stereo {
        switched.first = 1 + (switched.first.saturating_sub(1) / 2) * 2;
    }
    let format = surface::format_toggle(input.stereo, input.application.is_none(), move || {
        session.edit(Edit::Input(format_id.clone(), switched.clone()))
    });
    let route = surface::input_button(label.clone(), label, move || {
        let s = s.clone();
        let id = id.clone();
        let query = signal(String::new());
        let mut sources = Vec::new();
        for stereo in [input.stereo, !input.stereo] {
            for first in (1..=32 - u16::from(stereo)).step_by(if stereo { 2 } else { 1 }) {
                sources.push(TrackInput {
                    first,
                    stereo,
                    application: None,
                    ..input.clone()
                });
            }
        }
        let items = sources
            .iter()
            .enumerate()
            .map(|(index, source)| {
                let format = message(if source.stereo { "Stereo" } else { "Mono" });
                let label = input_label(source);
                let selected = input.application.is_none()
                    && input.first == source.first
                    && input.stereo == source.stereo;
                nsh_base::CommandItem::new(index.to_string(), label)
                    .keywords([format])
                    .checked(selected)
            })
            .collect::<Vec<_>>();
        let edit = s.clone();
        let channel = id.clone();
        let mut menu = view().gap_1().child(
            heron_native_ui::search::menu(message("Search inputs"), query, move || items.clone())
                .empty(
                    text(move || {
                        crate::i18n::formatted(
                            "No results for “{query}”",
                            &[("query", query.get())],
                        )
                    })
                    .p(px(8.))
                    .text_size(px(12.))
                    .text_color(rgb(palette().muted)),
                )
                .on_select(move |key: &SharedString| {
                    if let Ok(index) = key.parse::<usize>()
                        && let Some(source) = sources.get(index)
                    {
                        surface::close_popup();
                        edit.edit(Edit::Input(channel.clone(), source.clone()));
                    }
                }),
        );
        if cfg!(any(windows, target_os = "macos")) {
            let selected = id.clone();
            menu = menu.child(surface::menu_slot(
                message("Application audio"),
                move || {
                    let selected = selected.clone();
                    view()
                        .child(s.state.with_untracked(|state| {
                            state.as_ref().map(|state| {
                                super::super::record::application::selected_panel(
                                    s.clone(),
                                    state,
                                    move || selected.clone(),
                                )
                            })
                        }))
                        .into_element()
                },
            ));
        }
        menu.into_element()
    });
    surface::input_capsule(route, format).into_element()
}

pub(super) fn controls(s: Rc<Session>, state: &Snapshot, ch: &Channel) -> AnyElement {
    let p = palette();
    let mut row = view().flex_row().gap(px(5.)).justify_center();
    let mut inputs = view().h(px(20.)).flex_row().justify_end().items_center();
    let id = ch.id.clone();
    if ch.kind == "output" {
        let s = s.clone();
        inputs = inputs.child(surface::state_button(
            message("Bounce output"),
            "Bnc",
            false,
            p.action,
            move || {
                s.selected.set(id.clone());
                s.panels.export.set(true);
            },
        ));
    }
    let muted = ch.muted;
    let soloed = ch.soloed;
    let mute = s.clone();
    let id = ch.id.clone();
    row = row.child(surface::state_button(
        message("Mute"),
        "M",
        muted,
        p.mute,
        move || {
            mute.edit(Edit::Muted {
                id: id.clone(),
                enabled: !muted,
            })
        },
    ));
    if ch.kind == "master" {
        return view().gap(px(4.)).child(inputs).child(row).into_element();
    }
    let solo = s.clone();
    let id = ch.id.clone();
    row = row.child(surface::state_button(
        message("Solo"),
        "S",
        soloed,
        p.warning,
        move || {
            solo.edit(Edit::Soloed {
                id: id.clone(),
                enabled: !soloed,
            })
        },
    ));
    if ch.kind == "audio" {
        let input = state.inputs.get(&ch.id).cloned().unwrap_or_default();
        let arm = s.clone();
        let id = ch.id.clone();
        let armed = input.armed;
        let new_arm = TrackInput {
            armed: !armed,
            ..input.clone()
        };
        inputs = inputs.child(surface::state_button(
            message("Record arm"),
            "R",
            armed,
            p.record,
            move || arm.edit(Edit::Input(id.clone(), new_arm.clone())),
        ));
        let id = ch.id.clone();
        let monitoring = input.monitoring;
        let new_monitor = TrackInput {
            monitoring: !monitoring,
            ..input
        };
        inputs = inputs.child(surface::state_button(
            message("Input monitoring"),
            "I",
            monitoring,
            p.input,
            move || s.edit(Edit::Input(id.clone(), new_monitor.clone())),
        ))
    } else if ch.kind == "instrument" && ch.id != "metronome" {
        let input = state.midi_input(&ch.id);
        let arm = s.clone();
        let id = ch.id.clone();
        let armed = input.armed;
        let new_arm = MidiTrackInput {
            armed: !armed,
            ..input.clone()
        };
        inputs = inputs.child(surface::state_button(
            message("Record arm"),
            "R",
            armed,
            p.record,
            move || arm.edit(Edit::MidiInput(id.clone(), new_arm.clone())),
        ));
        let id = ch.id.clone();
        let monitoring = input.monitoring;
        let new_monitor = MidiTrackInput {
            monitoring: !monitoring,
            ..input
        };
        inputs = inputs.child(surface::state_button(
            message("Input monitoring"),
            "I",
            monitoring,
            p.input,
            move || s.edit(Edit::MidiInput(id.clone(), new_monitor.clone())),
        ))
    }
    view().gap(px(4.)).child(inputs).child(row).into_element()
}
