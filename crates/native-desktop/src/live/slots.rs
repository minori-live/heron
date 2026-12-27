use super::{
    Session,
    controls::{Sheet, Workspace},
    worker::State,
};
use crate::{
    app::{action, dialog},
    i18n::message,
    plugin_instance::Choice,
    plugin_picker, plugin_routing,
};
use heron_dsp_runtime::protocol::PluginAudioMode as Mode;
use heron_native_ui::{feedback, palette, strip};
use heron_project_document::live::*;
use nsh_core::prelude::*;
use std::rc::Rc;

struct Chain<'a> {
    channel: &'a str,
    instrument: Option<&'a ResolvedPlugin>,
    effects: Vec<&'a ResolvedPlugin>,
    mono_input: bool,
}

impl<'a> Chain<'a> {
    fn new(rig: &'a LiveActivation, channel: &'a str) -> Self {
        let mut effects = Vec::new();
        let mut instrument = None;
        for slot in rig.plugins.iter().filter(|p| p.channel == channel) {
            if slot.instrument {
                instrument = Some(slot);
            } else {
                effects.push(slot);
            }
        }
        effects.sort_by_key(|p| p.slot);
        Self {
            channel,
            instrument,
            effects,
            mono_input: rig
                .inputs
                .get(channel)
                .is_some_and(|ports| ports.len() == 1),
        }
    }

    fn instrument(&self) -> Target {
        Target {
            channel: self.channel.to_owned(),
            instrument: true,
            mono: self.mono_input,
            slot: 0,
            replacing: self.instrument.map(|p| p.id.clone()),
        }
    }

    // The picker needs the width arriving at the slot, including when the
    // current processor changes that width (e.g. mono to stereo).
    fn effect(&self, index: usize) -> Target {
        let existing = self.effects.get(index);
        let previous = index
            .checked_sub(1)
            .and_then(|i| self.effects.get(i))
            .copied();
        let mono = previous
            .or(self.instrument)
            .map_or(self.mono_input, |p| p.audio.mode == Mode::Mono);
        Target {
            channel: self.channel.to_owned(),
            instrument: false,
            mono,
            slot: existing.map_or_else(
                || previous.map_or(0, |p| p.slot.saturating_add(1)),
                |p| p.slot,
            ),
            replacing: existing.map(|p| p.id.clone()),
        }
    }

    fn moves(&self, index: usize) -> Vec<(&'static str, String)> {
        [
            ("Move up", index.checked_sub(1)),
            ("Move down", index.checked_add(1)),
        ]
        .into_iter()
        .filter_map(|(label, i)| Some((label, self.effects.get(i?)?.id.clone())))
        .collect()
    }
}

#[derive(Clone, PartialEq)]
struct Target {
    channel: String,
    instrument: bool,
    mono: bool,
    slot: u32,
    replacing: Option<String>,
}

type Replacement = Signal<Option<(Target, Choice)>>;

impl Target {
    fn picker(
        self,
        session: Rc<Session>,
        pending: Replacement,
        trigger: impl IntoElement,
    ) -> impl IntoElement {
        strip::picker_popup(trigger, move || {
            let session = session.clone();
            let target = self.clone();
            plugin_picker::panel(self.instrument, self.mono, move |choice| {
                target.choose(&session, pending, choice);
            })
            .into_element()
        })
    }

    fn choose(&self, session: &Rc<Session>, pending: Replacement, choice: Choice) {
        if self.instrument && self.replacing.is_some() {
            pending.set(Some((self.clone(), choice)));
        } else {
            self.install(session, choice);
        }
    }

    fn install(&self, session: &Rc<Session>, choice: Choice) {
        if !session.state.with_untracked(|state| {
            state
                .as_ref()
                .is_some_and(|s| !s.running && s.layer == "project")
        }) {
            return;
        }
        let mut locator = choice.locator;
        if let Some(key) = choice.builtin {
            locator.artifact_path = format!("builtin:{key}");
        }
        let id = session.operation();
        let mut edits = Vec::new();
        if let Some(prior) = &self.replacing {
            edits.push(LiveEdit::RemovePlugin { id: prior.clone() });
        }
        edits.push(if self.instrument {
            LiveEdit::AddInstrument {
                id: id.clone(),
                channel: self.channel.clone(),
                locator,
            }
        } else {
            LiveEdit::AddPlugin {
                id: id.clone(),
                channel: self.channel.clone(),
                slot: self.slot,
                locator,
            }
        });
        if !choice.audio.is_default() {
            edits.push(LiveEdit::ConfigurePlugin {
                id,
                audio: choice.audio,
            });
        }
        session.edit(edits);
    }
}

// Keep confirmation in the channel/rack owner. Selecting a choice closes
// the entire menu chain before the dialog receives keyboard focus.
fn confirm(session: Rc<Session>, pending: Replacement) -> impl IntoElement {
    dynamic(move || {
        let (target, choice) = pending.get()?;
        let session = session.clone();
        let cancel = move || pending.set(None);
        Some(dialog::form(
            dialog::Header {
                category: "Instrument",
                title: || message("Replace the current instrument?"),
                description: String::new(),
            },
            440.,
            || false,
            cancel,
            text(choice.name.clone()).truncate(),
            Some(
                dialog::actions()
                    .child(dialog::secondary("Cancel", cancel))
                    .child(dialog::danger("Replace instrument", move || {
                        pending.set(None);
                        target.install(&session, choice.clone());
                    }))
                    .into_element(),
            ),
        ))
    })
}

pub(super) fn name(slot: &ResolvedPlugin) -> String {
    if let Some(name) = plugin_picker::display_name(&slot.locator) {
        return name;
    }
    slot.locator
        .artifact_path
        .strip_prefix("builtin:")
        .map(|id| {
            id.strip_prefix("live.minori.heron.")
                .unwrap_or(id)
                .to_owned()
        })
        .unwrap_or_else(|| {
            std::path::Path::new(&slot.locator.artifact_path)
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| slot.locator.native_id.clone())
        })
}

fn routing(
    s: Rc<Session>,
    slot: &ResolvedPlugin,
    sources: Vec<(String, String)>,
) -> impl IntoElement + use<> {
    let id = slot.id.clone();
    plugin_routing::panel(
        plugin_routing::Slot {
            locator: slot.locator.clone(),
            builtin: None,
            instrument: slot.instrument,
            audio: slot.audio.clone(),
        },
        sources,
        move |audio| {
            s.edit(vec![LiveEdit::ConfigurePlugin {
                id: id.clone(),
                audio,
            }])
        },
    )
}

fn picker_button(label: &'static str) -> impl IntoElement {
    let label = message(label);
    feedback::select_trigger(view())
        .accessible(true)
        .focusable(true)
        .role(AccessibilityRole::Button)
        .cursor_pointer()
        .min_h(px(28.))
        .px(px(10.))
        .rounded(px(5.))
        .flex_row()
        .gap(px(8.))
        .items_center()
        .justify_between()
        .border_1()
        .border_color(|| rgb(palette().border))
        .label(label.clone())
        .child(text(label).text_size(px(12.)))
        .child(text("›").text_size(px(15.)))
}

pub(super) fn strip_slots(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
    c: &LiveChannel,
) -> (Option<AnyElement>, AnyElement) {
    if c.kind == ChannelKind::Master {
        return (None, strip::indicator(message("No insert")).into_element());
    }
    let editable = !state.running && state.layer == "project";
    let chain = Chain::new(&state.rig, &c.id);
    let pending = signal(None);
    let occupied = |slot: &ResolvedPlugin, index: Option<usize>| {
        let field = Field::PluginEnabled {
            id: slot.id.clone(),
        };
        let enabled = !state
            .rig
            .fields
            .get(&field)
            .is_some_and(|f| f.value == FieldValue::Scalar(0.));
        let toggle = s.clone();
        let open = s.clone();
        let id = slot.id.clone();
        let mut face = strip::Insert {
            name: name(slot),
            instrument: slot.instrument,
            badge: plugin_routing::badge(slot.audio.mode),
            enabled,
            missing: false,
            grip: None,
            toggle: Some(Rc::new(move || {
                toggle.set(
                    field.clone(),
                    Some(FieldValue::Scalar(if enabled { 0. } else { 1. })),
                )
            })),
            remove: None,
            options: None,
        };
        if editable {
            let remove = s.clone();
            let key = id.clone();
            face.remove = Some(Rc::new(move || {
                remove.edit(vec![LiveEdit::RemovePlugin { id: key.clone() }])
            }));
        }
        let slot = slot.clone();
        let target = index.map_or_else(|| chain.instrument(), |i| chain.effect(i));
        let moves = index.map(|i| chain.moves(i)).unwrap_or_default();
        let edit = s.clone();
        face.options = Some(Rc::new(move || {
            let session = edit.clone();
            let channel = slot.channel.clone();
            let key = slot.id.clone();
            let mut menu =
                view()
                    .gap_1()
                    .child(text(name(&slot)).text_xs())
                    .child(strip::menu_action(message("Show parameters"), move || {
                        w.channel.set(channel.clone());
                        w.sheet.set(Some(Sheet::Parameters));
                        let id = key.clone();
                        session
                            .run(move |s| async move { super::parameters::inspect(&s, id).await })
                    }));
            if !editable {
                return menu.into_element();
            }
            menu = menu.child(target.clone().picker(
                edit.clone(),
                pending,
                picker_button("Replace plug-in"),
            ));
            for (label, other) in &moves {
                let session = edit.clone();
                let id = slot.id.clone();
                let other = other.clone();
                menu = menu.child(strip::menu_action(message(label), move || {
                    session.edit(vec![LiveEdit::MovePlugin {
                        id: id.clone(),
                        other: other.clone(),
                    }])
                }));
            }
            let sources = edit.state.with_untracked(|state| {
                state
                    .as_ref()
                    .map(|state| {
                        plugin_routing::Sources::live(&state.rig).for_channel(&slot.channel)
                    })
                    .unwrap_or_default()
            });
            menu.child(routing(edit.clone(), &slot, sources))
                .into_element()
        }));
        strip::insert(face, move || open.open_editor(id.clone())).into_element()
    };
    let instrument = if let Some(slot) = chain.instrument {
        Some(
            view()
                .child(occupied(slot, None))
                .child(confirm(s.clone(), pending))
                .into_element(),
        )
    } else if c.kind == ChannelKind::Instrument && editable {
        Some(
            chain
                .instrument()
                .picker(
                    s.clone(),
                    pending,
                    strip::empty_instrument(message("Choose instrument")),
                )
                .into_element(),
        )
    } else {
        None
    };
    let mut effects = view().gap(px(1.));
    for (index, slot) in chain.effects.iter().enumerate() {
        effects = effects.child(occupied(slot, Some(index)));
    }
    if editable {
        effects = effects.child(chain.effect(chain.effects.len()).picker(
            s,
            pending,
            strip::empty_slot(message("Add audio effect"), false),
        ));
    }
    (instrument, effects.into_element())
}

fn browsed(
    session: Rc<Session>,
    effect: Target,
    instrument: Option<Target>,
    pending: Replacement,
    selected: Signal<Option<Vec<Choice>>>,
) -> impl IntoElement {
    dynamic(move || {
        let choices = selected.get()?;
        let mut row = view().flex_row().flex_wrap().gap_2().items_center();
        let cancel = move || selected.set(None);
        let mut available = false;
        for target in [&effect].into_iter().chain(instrument.as_ref()) {
            let list = choices
                .iter()
                .filter(|item| item.instrument == target.instrument)
                .cloned()
                .collect::<Vec<_>>();
            let Some(first) = list.first() else { continue };
            if !available {
                let filename = std::path::Path::new(&first.locator.artifact_path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                row = row.child(text(filename).truncate().text_size(px(13.)).flex_1());
                available = true;
            }
            let label = if target.instrument {
                "Instrument"
            } else {
                "Audio FX"
            };
            let target = target.clone();
            let session = session.clone();
            row = row.child(strip::picker_popup(picker_button(label), move || {
                let target = target.clone();
                let session = session.clone();
                plugin_picker::from_choices(list.clone(), target.mono, move |choice| {
                    cancel();
                    target.choose(&session, pending, choice);
                })
                .into_element()
            }));
        }
        if !available {
            row = row.child(
                text(message("No matching plug-ins"))
                    .text_size(px(13.))
                    .flex_1(),
            );
        }
        Some(row.child(dialog::secondary("Cancel", cancel)))
    })
}

pub(super) fn rack(s: Rc<Session>, state: &State, selected: String) -> impl IntoElement + use<> {
    let mut rows = Vec::new();
    if !state.running && state.layer == "project" {
        let Some(channel) = state
            .rig
            .channels
            .iter()
            .find(|c| c.id == selected && c.kind != ChannelKind::Master)
        else {
            return view();
        };
        let chain = Chain::new(&state.rig, &selected);
        let pending = signal(None);
        let mut header = view().flex_row().flex_wrap().gap_2().items_center().child(
            text(channel.name.clone())
                .min_w(px(90.))
                .flex_1()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate(),
        );
        if channel.kind == ChannelKind::Instrument {
            let label = if chain.instrument.is_some() {
                "Replace instrument"
            } else {
                "Choose instrument"
            };
            header = header.child(chain.instrument().picker(
                s.clone(),
                pending,
                picker_button(label),
            ));
        }
        header = header.child(chain.effect(chain.effects.len()).picker(
            s.clone(),
            pending,
            picker_button("Add audio effect"),
        ));
        let selected_file = signal(None);
        let scan = s.clone();
        header = header.child(dialog::secondary("Browse plug-in", move || {
            scan.run(move |_| async move {
                if let Some(list) = crate::plugin_instance::choices().await? {
                    selected_file.try_set(Some(list));
                }
                Ok(())
            })
        }));
        rows.push(header.into_element());
        rows.push(
            browsed(
                s.clone(),
                chain.effect(chain.effects.len()),
                (channel.kind == ChannelKind::Instrument).then(|| chain.instrument()),
                pending,
                selected_file,
            )
            .into_element(),
        );
        rows.push(confirm(s.clone(), pending).into_element());
        let sources = plugin_routing::Sources::live(&state.rig).for_channel(&selected);
        for (index, p) in chain
            .instrument
            .into_iter()
            .map(|p| (None, p))
            .chain(chain.effects.iter().enumerate().map(|(i, p)| (Some(i), *p)))
        {
            let edit = s.clone();
            let id = p.id.clone();
            let open = s.clone();
            let slot = id.clone();
            let mut menu = view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .child(action("Open editor", move || {
                    open.open_editor(slot.clone())
                }))
                .child(action("Remove plug-in", move || {
                    edit.edit(vec![LiveEdit::RemovePlugin { id: id.clone() }])
                }));
            if let Some(i) = index {
                menu = menu.child(chain.effect(i).picker(
                    s.clone(),
                    pending,
                    picker_button("Replace plug-in"),
                ));
                for (label, other) in chain.moves(i) {
                    let id = p.id.clone();
                    let edit = s.clone();
                    menu = menu.child(action(label, move || {
                        edit.edit(vec![LiveEdit::MovePlugin {
                            id: id.clone(),
                            other: other.clone(),
                        }])
                    }));
                }
            }
            rows.push(
                view()
                    .gap_2()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(rgb(palette().border))
                    .child(
                        text(name(p))
                            .tooltip(feedback::tip(text(p.locator.native_id.clone())))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(menu)
                    .child(routing(s.clone(), p, sources.clone()))
                    .into_element(),
            );
        }
    } else if state.running {
        for plugin in state.rig.plugins.iter().filter(|p| p.channel == selected) {
            let s = s.clone();
            let id = plugin.id.clone();
            let open = s.clone();
            let slot = id.clone();
            rows.push(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(action("Open editor", move || {
                        open.open_editor(slot.clone())
                    }))
                    .child(action(
                        message("Read {plugin} state for capture")
                            .replace("{plugin}", &name(plugin)),
                        move || {
                            let id = id.clone();
                            s.run(move |s| async move {
                                let instance = s
                                    .active_ids
                                    .borrow()
                                    .get(&id)
                                    .cloned()
                                    .ok_or("Plug-in is inactive")?;
                                let state =
                                    crate::plugin_instance::state(&s.audio, &instance).await?;
                                s.worker()?
                                    .with(move |d| {
                                        d.observe(
                                            Field::PluginState { id },
                                            FieldValue::State(state),
                                        )
                                    })
                                    .await
                            })
                        },
                    ))
                    .into_element(),
            );
        }
    }
    view().gap(px(12.)).child(rows)
}

#[test]
fn live_picker_uses_the_width_entering_each_sparse_slot() {
    use heron_dsp_runtime::protocol::{PluginFormat, PluginLocator};
    let plugin = |id: &str, slot, instrument, mode| ResolvedPlugin {
        id: id.into(),
        channel: "keys".into(),
        slot,
        instrument,
        locator: PluginLocator {
            format: PluginFormat::Vst3,
            artifact_path: String::new(),
            native_id: id.into(),
        },
        audio: heron_project_document::plugin_audio::PluginAudio {
            mode,
            ..Default::default()
        },
    };
    let source = plugin("instrument", 0, true, Mode::Mono);
    let effect = plugin("effect", 4, false, Mode::MonoToStereo);
    let chain = Chain {
        channel: "keys",
        instrument: Some(&source),
        effects: vec![&effect],
        mono_input: false,
    };
    let replace = chain.effect(0);
    assert!(replace.mono);
    assert_eq!(replace.slot, 4);
    assert_eq!(replace.replacing.as_deref(), Some("effect"));
    let append = chain.effect(1);
    assert!(!append.mono);
    assert_eq!(append.slot, 5);
    assert!(append.replacing.is_none());
}
