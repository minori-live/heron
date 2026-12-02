use super::model::Input;
use super::*;
use crate::{
    app::action,
    i18n::{caption, formatted},
};
use heron_project_document::studio_plugins::PluginEdit;
use nsh_core::{
    element::input,
    file_dialog::{FileFilter, OpenDialog, SaveDialog},
};

#[derive(Clone, Copy)]
struct Choices {
    port: Signal<Option<String>>,
    mode: Signal<Input>,
    profile: Signal<String>,
}

impl Controller {
    fn arm(&self, learn: Learn) {
        let _ = self.studio.audio.host.drain_midi_control_events();
        self.learn.set(Some(learn));
    }
    fn inspect(self: &Rc<Self>, id: String) {
        let c = self.clone();
        if c.studio.busy.get_untracked() {
            return;
        }
        c.studio.busy.set(true);
        c.studio.tasks.spawn(async move {
            let result = async {
                let state = c
                    .studio
                    .state
                    .get_untracked()
                    .ok_or_else(|| message("Open a Studio document"))?;
                let doc = c
                    .studio
                    .document
                    .borrow()
                    .clone()
                    .ok_or_else(|| message("Open a Studio document"))?;
                let handle = c
                    .studio
                    .rack
                    .open_slot(
                        &c.studio.audio,
                        &doc,
                        &state,
                        &id,
                        c.studio.next_operation(),
                    )
                    .await?;
                let parameters =
                    crate::plugin_instance::controllable_parameters(&c.studio.audio, &handle)
                        .await?;
                c.parameters.set(Some((id, parameters)));
                Ok::<(), String>(())
            }
            .await;
            if let Err(e) = result {
                c.studio.status.set(e);
            }
            c.studio.busy.set(false);
        });
    }
    fn file(self: &Rc<Self>, export: bool) {
        let c = self.clone();
        self.studio.tasks.spawn(async move {
            let result = async {
                if export {
                    let Some(path) = pick_save_path(
                        SaveDialog::new()
                            .title(message("Export MIDI mappings"))
                            .filter(FileFilter::new("JSON", ["json"])),
                    )
                    .await?
                    else {
                        return Ok(());
                    };
                    let bytes = serde_json::to_vec_pretty(c.prefs.get_untracked().as_ref())
                        .map_err(|e| e.to_string())?;
                    blocking(move || std::fs::write(path, bytes))
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                } else {
                    let Some(path) = pick_paths(
                        OpenDialog::files()
                            .title(message("Import MIDI mappings"))
                            .filter(FileFilter::new("JSON", ["json"])),
                    )
                    .await?
                    .and_then(|v| v.into_iter().next()) else {
                        return Ok(());
                    };
                    let bytes = blocking(move || std::fs::read(path))
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    let mut source: serde_json::Value =
                        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                    if let Some(p) = source.get_mut("midiControl") {
                        source = p.take();
                    }
                    c.save(serde_json::from_value(source).map_err(|e| e.to_string())?)?;
                }
                Ok::<(), String>(())
            }
            .await;
            if let Err(error) = result {
                c.studio.status.set(error);
            }
        });
    }
}

fn choose(c: Rc<Controller>, choices: Choices, label: String, target: Target) -> impl IntoElement {
    action(label, move || {
        let continuous = target.continuous();
        c.arm(Learn {
            port: choices.port.get_untracked(),
            input: if continuous {
                choices.mode.get_untracked()
            } else {
                Input::Absolute
            },
            profile: continuous.then(|| {
                let explicit = choices.profile.get_untracked();
                if !explicit.is_empty() {
                    return explicit;
                }
                match (choices.mode.get_untracked(), &target) {
                    (Input::Relative { .. }, _) => transforms::NORMAL,
                    (
                        _,
                        Target::Mixer {
                            parameter: Parameter::Gain,
                            ..
                        },
                    ) => "builtin:absolute-daw-fader",
                    _ => transforms::LINEAR,
                }
                .into()
            }),
            target: target.clone(),
            replace: None,
        });
    })
}
fn name(parameter: Parameter) -> String {
    message(match parameter {
        Parameter::Gain => "Gain",
        Parameter::Pan => "Pan",
        Parameter::Mute => "Mute",
        Parameter::Solo => "Solo",
    })
}
fn description(t: &Target) -> String {
    match t {
        Target::ApplicationCommand { command } => crate::app::COMMANDS
            .iter()
            .find(|e| e.0 == command)
            .map_or_else(|| command.clone(), |e| message(e.1)),
        Target::Mixer {
            channel_index,
            parameter,
            behavior,
        } => {
            let suffix = match behavior {
                Some(Behavior::Toggle) => format!(" ({})", message("Toggle")),
                Some(Behavior::Absolute) => format!(" ({})", message("Absolute")),
                None => String::new(),
            };
            format!(
                "{} {} · {}{suffix}",
                message("Mixer"),
                u32::from(*channel_index) + 1,
                name(*parameter)
            )
        }
        Target::PluginParameter {
            control_alias,
            parameter_key,
        } => format!("{control_alias} · {parameter_key}"),
    }
}
fn sources(c: Rc<Controller>, choices: Choices) -> impl IntoElement {
    let refresh = c.clone();
    let mut layout = view().gap_1().child(action("Refresh MIDI ports", move || {
        let c = refresh.clone();
        c.studio.tasks.spawn(async move {
            match c
                .studio
                .audio
                .request(ControlCommand::MidiInputSnapshot)
                .await
            {
                Ok(ControlResult::MidiInputSnapshot { midi_input }) => {
                    c.ports.set(midi_input.ports)
                }
                Err(e) => c.studio.status.set(e),
                _ => c.studio.status.set(message("Could not read MIDI ports")),
            }
        });
    }));
    layout = layout.child(action(
        if choices.port.get().is_none() {
            format!("✓ {}", message("Learn from all ports"))
        } else {
            message("Learn from all ports")
        },
        move || choices.port.set(None),
    ));
    let prefs = c.prefs.get();
    let mut ports = std::collections::BTreeMap::new();
    for b in &prefs.bindings {
        ports.insert(b.address.port_id.clone(), b.address.port_name.clone());
    }
    for p in c.ports.get() {
        ports.insert(p.id, p.name);
    }
    for (id, name) in ports {
        let enabled = !prefs.disabled_ports.contains(&id);
        let toggle = c.clone();
        let pick = id.clone();
        let label = if choices.port.get().as_ref() == Some(&id) {
            format!("✓ {name}")
        } else {
            name
        };
        layout = layout.child(
            view()
                .flex_row()
                .gap_1()
                .child(action(label, move || choices.port.set(Some(pick.clone()))))
                .child(action(
                    if enabled {
                        "Disable control input"
                    } else {
                        "Enable control input"
                    },
                    move || {
                        toggle.change(|p| {
                            if enabled {
                                p.disabled_ports.insert(id.clone());
                            } else {
                                p.disabled_ports.remove(&id);
                            }
                        })
                    },
                )),
        );
    }
    layout
}
fn modes(c: Rc<Controller>, choices: Choices) -> impl IntoElement {
    let mut layout = view().gap_1();
    let mut row = view().flex_row().gap_1();
    for (mode, label) in [
        (Input::Absolute, "Absolute"),
        (
            Input::Relative {
                encoding: Encoding::One127,
            },
            "Relative 1/127",
        ),
        (
            Input::Relative {
                encoding: Encoding::TwosComplement,
            },
            "Two’s complement",
        ),
        (
            Input::Relative {
                encoding: Encoding::BinaryOffset,
            },
            "Binary offset",
        ),
    ] {
        let prefix = if choices.mode.get() == mode {
            "✓ "
        } else {
            ""
        };
        row = row.child(action(format!("{prefix}{}", message(label)), move || {
            choices.mode.set(mode);
            choices.profile.set(String::new());
        }));
    }
    layout = layout.child(row);
    let mut row = view().flex_row().gap_1().child(action(
        if choices.profile.get().is_empty() {
            format!("✓ {}", message("Target default"))
        } else {
            message("Target default")
        },
        move || choices.profile.set(String::new()),
    ));
    for p in c.prefs.get().profiles() {
        if matches!(p.shape, transforms::Shape::Absolute { .. })
            != (choices.mode.get() == Input::Absolute)
        {
            continue;
        }
        let id = p.id.clone();
        let prefix = if id == choices.profile.get() {
            "✓ "
        } else {
            ""
        };
        let displayed = match id.as_str() {
            transforms::LINEAR => message("Linear"),
            "builtin:absolute-daw-fader" => message("DAW fader"),
            "builtin:absolute-reverse-linear" => message("Reverse linear"),
            transforms::NORMAL => message("Relative normal"),
            "builtin:relative-fine" => message("Relative fine"),
            _ => p.name.clone(),
        };
        row = row.child(action(format!("{prefix}{displayed}"), move || {
            choices.profile.set(id.clone())
        }));
    }
    layout.child(row)
}
fn mixer(c: Rc<Controller>, choices: Choices, state: &Snapshot) -> impl IntoElement + use<> {
    let mut layout = view().gap_1();
    for (index, channel) in ordered(state).into_iter().enumerate().take(4096) {
        let mut row = view().flex_row().gap_1().items_center().child(text(format!(
            "{} · {}",
            index + 1,
            channel.name
        )));
        for (parameter, behavior) in [
            (Parameter::Gain, None),
            (Parameter::Pan, None),
            (Parameter::Mute, Some(Behavior::Toggle)),
            (Parameter::Solo, Some(Behavior::Toggle)),
            (Parameter::Mute, Some(Behavior::Absolute)),
            (Parameter::Solo, Some(Behavior::Absolute)),
        ] {
            let label = if behavior == Some(Behavior::Absolute) {
                format!("{} ({})", name(parameter), message("Absolute"))
            } else {
                name(parameter)
            };
            row = row.child(choose(
                c.clone(),
                choices,
                label,
                Target::Mixer {
                    channel_index: index as u16,
                    parameter,
                    behavior,
                },
            ));
        }
        layout = layout.child(row);
    }
    layout
}
fn plugins(c: Rc<Controller>, choices: Choices, state: &Snapshot) -> impl IntoElement + use<> {
    let mut layout = view().gap_1();
    for slot in &state.plugins {
        let id = slot.slot.id.clone();
        let alias = slot.control_alias.clone().unwrap_or_default();
        let entry = signal(alias.clone());
        let assign = c.studio.clone();
        let inspect = c.clone();
        let select = id.clone();
        layout = layout.child(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(text(slot.slot.name.clone()))
                .child(
                    input()
                        .label(message("Plug-in control alias"))
                        .w(px(145.))
                        .value(entry)
                        .on_change(move |v: &str| entry.set(v.into())),
                )
                .child(action("Set alias", move || {
                    assign.edit(Edit::Plugin(PluginEdit::Alias {
                        id: id.clone(),
                        alias: entry.get_untracked().trim().into(),
                    }))
                }))
                .child(action("Show parameters", move || {
                    inspect.inspect(select.clone())
                })),
        );
        if let Some((id, params)) = c.parameters.get()
            && id == slot.slot.id
            && !alias.is_empty()
        {
            for p in params {
                layout = layout.child(choose(
                    c.clone(),
                    choices,
                    p.title,
                    Target::PluginParameter {
                        control_alias: alias.clone(),
                        parameter_key: p.parameter_key,
                    },
                ));
            }
        }
    }
    layout
}
pub(super) fn panel(c: Rc<Controller>) -> impl IntoElement {
    let show = signal(false);
    let choices = Choices {
        port: signal(None),
        mode: signal(Input::Absolute),
        profile: signal(String::new()),
    };
    let section = signal(0);
    // Saving a profile replaces the preferences and rebuilds their controls.
    // The open draft must outlive that rebuild until the save handler closes it.
    let profile_draft = signal(None);
    effect(move || {
        let _ = (show.get(), choices.mode.get(), choices.profile.get());
        profile_draft.set(None);
    });
    let open = c.clone();
    let save = c.clone();
    let controls = c.clone();
    let learn = c.learn;
    effect(move || {
        if !show.get() {
            learn.set(None);
        }
    });
    view()
        .gap_1()
        .child(action("MIDI control mappings", move || {
            show.update(|v| *v = !*v)
        }))
        .child(dynamic(move || {
            if !show.get() {
                return None;
            }
            let c = controls.clone();
            let open = open.clone();
            let save = save.clone();
            let mut layout = view().gap_2().child(
                view()
                    .flex_row()
                    .gap_1()
                    .child(action("Import MIDI mappings", move || open.file(false)))
                    .child(action("Export MIDI mappings", move || save.file(true))),
            );
            layout = layout
                .child(sources(c.clone(), choices))
                .child(modes(c.clone(), choices))
                .child(super::profile_editor::panel(
                    c.clone(),
                    choices.profile,
                    choices.mode,
                    profile_draft,
                ));
            for b in c.prefs.get().bindings.iter().cloned() {
                let again = c.clone();
                let remove = c.clone();
                let id = b.id.clone();
                let label = format!(
                    "{} · Ch {} · {} {} → {}",
                    b.address.port_name,
                    b.address.channel + 1,
                    message(if b.address.kind == Kind::Note {
                        "Note"
                    } else {
                        "CC"
                    }),
                    b.address.number,
                    description(&b.target)
                );
                layout = layout.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(text(label))
                        .child(action("Learn again", move || {
                            again.arm(Learn {
                                port: choices.port.get_untracked(),
                                input: b.input,
                                target: b.target.clone(),
                                profile: b.transform_profile_id.clone(),
                                replace: Some(b.id.clone()),
                            })
                        }))
                        .child(action("Remove binding", move || {
                            remove.change(|prefs| prefs.bindings.retain(|b| b.id != id))
                        })),
                );
            }
            if let Some(learn) = c.learn.get() {
                let cancel = c.clone();
                layout = layout.child(
                    view()
                        .flex_row()
                        .gap_1()
                        .items_center()
                        .child(text(formatted(
                            "Move a MIDI control for {target}",
                            &[("target", description(&learn.target))],
                        )))
                        .child(action("Cancel Learn", move || cancel.learn.set(None))),
                );
            }
            let mut tabs = view().flex_row().gap_1();
            for (i, title) in [
                (0, "Mixer targets"),
                (1, "Plug-in targets"),
                (2, "Application commands"),
            ] {
                tabs = tabs.child(action(
                    if section.get() == i {
                        format!("✓ {}", message(title))
                    } else {
                        message(title)
                    },
                    move || section.set(i),
                ));
            }
            layout = layout.child(tabs);
            if section.get() == 2 {
                for &(id, label, _) in crate::app::COMMANDS {
                    layout = layout.child(choose(
                        c.clone(),
                        choices,
                        message(label),
                        Target::ApplicationCommand { command: id.into() },
                    ));
                }
            } else if let Some(state) = c.studio.state.get() {
                if section.get() == 0 {
                    layout = layout.child(mixer(c, choices, &state));
                } else {
                    layout = layout.child(plugins(c, choices, &state));
                }
            } else {
                layout = layout.child(caption("Open a Studio document"));
            }
            Some(layout)
        }))
}
