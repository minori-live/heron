//! Keep context menus on the NSH workspace window. The desktop popup API
//! targets the host window, which is hidden on embedded Windows builds.
use super::{Edit, Session, commands, musical_playhead};
use crate::{
    i18n::message,
    studio::{Dock, RightPanel, mixer},
};
use heron_dsp_runtime::{protocol::TrackFreezeMode, tempo::TempoMap};
use heron_native_ui::{menu, palette};
use heron_project_document::Channel;
use nsh_base::{
    ContextMenuElement, ContextMenuEvents, MenuItemElement, context_menu, menu_item, menu_separator,
};
use nsh_core::prelude::*;
use std::rc::Rc;

fn context(
    trigger: impl IntoElement,
    session: &Rc<Session>,
    channel: Option<&str>,
    select: impl Fn(&Session) + 'static,
) -> ContextMenuElement {
    let s = session.clone();
    let id = channel.map(str::to_owned);
    context_menu()
        .trigger(trigger)
        .offset(px(2.))
        .margin(px(8.))
        .popup_class(|| Some(menu::popup_class().into()))
        .on_open_change(move |e: &ContextMenuEvents| {
            if matches!(e, ContextMenuEvents::OpenChange(true, _)) {
                s.focus_arrangement();
                if let Some(id) = &id {
                    s.selected.set(id.clone());
                }
                select(&s);
            }
        })
}

fn item(label: &str, choose: impl Fn() + 'static) -> MenuItemElement {
    row(label, None, choose)
}

fn row(label: &str, checked: Option<bool>, choose: impl Fn() + 'static) -> MenuItemElement {
    let title = message(label);
    menu_item()
        .app_class(menu::item_class())
        .accessibility_label(title.clone())
        .checked(move || checked)
        .on_select(choose)
        .child(
            text(if checked == Some(true) { "✓" } else { "" })
                .w(px(16.))
                .flex_shrink_0()
                .text_color(rgb(palette().action)),
        )
        .child(text(title).flex_1())
}

fn separator() -> impl IntoElement {
    menu_separator().app_class(menu::separator_class())
}

fn toggle(label: &str, checked: bool, choose: impl Fn() + 'static) -> MenuItemElement {
    row(label, Some(checked), choose)
}

fn inspect(session: &Session) -> MenuItemElement {
    let inspector = session.panels.inspector;
    toggle("Inspector", inspector.get_untracked(), move || {
        inspector.set(!inspector.get_untracked());
    })
}

pub(super) fn clip(
    trigger: impl IntoElement,
    session: &Rc<Session>,
    id: &str,
    channel: &str,
    midi: bool,
    map: Rc<TempoMap>,
) -> ContextMenuElement {
    let target = id.to_owned();
    let id = id.to_owned();
    let s = session.clone();
    context(trigger, session, Some(channel), move |s| {
        if midi {
            s.select_midi_clip(&target, false);
        } else {
            s.select_audio_clip(Some(target.clone()));
        }
    })
    .child(dynamic(move || {
        let (split, trim) = commands::playhead_actions(&s, &map, &id, midi);
        let command = |label: &str, command: &'static str| {
            let s = s.clone();
            item(label, move || commands::run(&s, command))
        };
        let open = if midi {
            let s = s.clone();
            item("Open in piano roll", move || s.open_selected_midi())
        } else {
            inspect(&s)
        };
        view()
            .child(open)
            .child(separator())
            .child(command("Cut", "edit.cut"))
            .child(command("Copy", "edit.copy"))
            .child(command("Duplicate", "edit.duplicate"))
            .child(separator())
            .child(command("Split at playhead", "edit.split-at-playhead").disabled(!split))
            .child(command("Trim start to playhead", "edit.trim-start").disabled(!trim))
            .child(command("Trim end to playhead", "edit.trim-end").disabled(!trim))
            .child((!midi).then(|| {
                let has_fades = s.state.with_untracked(|state| {
                    state.as_ref().is_some_and(|state| {
                        state.clips.iter().any(|c| {
                            c.id == id && (c.placement.fade_in != 0 || c.placement.fade_out != 0)
                        })
                    })
                });
                command("Reset fades", "edit.reset-fades").disabled(!has_fades)
            }))
            .child(separator())
            .child(
                command("Delete", "edit.delete")
                    .destructive(true)
                    .text_color(rgb(palette().record)),
            )
    }))
}

pub(super) fn lane(
    trigger: impl IntoElement,
    session: &Rc<Session>,
    channel: &Channel,
    map: Rc<TempoMap>,
) -> ContextMenuElement {
    let s = session.clone();
    let id = channel.id.clone();
    let midi = channel.kind == "instrument";
    context(trigger, session, Some(&id), |s| s.select_audio_clip(None))
        .flex_1()
        .min_w(px(0.))
        .child(dynamic(move || {
            let mut menu = view();
            if midi {
                let start = musical_playhead(&s, &map).unwrap_or_default();
                let length = super::bar_length(&map, start);
                let s = s.clone();
                let id = id.clone();
                menu = menu.child(item("New MIDI region at playhead", move || {
                    s.edit(Edit::NewMidiClip {
                        channel: id.clone(),
                        start,
                        length,
                    });
                    s.panels.dock.set(Some(Dock::PianoRoll));
                }));
            }
            let paste = s.clone();
            let compatible = s.viewport.clipboard.with_untracked(|source| {
                matches!(
                    (source, midi),
                    (Some(commands::Region::Audio(_)), false)
                        | (Some(commands::Region::Midi(_)), true)
                )
            });
            let right = s.panels.right;
            menu.child(
                item("Paste at playhead", move || {
                    commands::run(&paste, "edit.paste")
                })
                .disabled(!compatible),
            )
            .child(separator())
            .child(inspect(&s))
            .child(toggle(
                "Media",
                right.get_untracked() == Some(RightPanel::Media),
                move || {
                    right.set(
                        (right.get_untracked() != Some(RightPanel::Media))
                            .then_some(RightPanel::Media),
                    )
                },
            ))
        }))
}

pub(super) fn background(trigger: impl IntoElement, session: &Rc<Session>) -> ContextMenuElement {
    let audio = session.clone();
    let instrument = session.clone();
    context(trigger, session, None, |s| s.select_audio_clip(None))
        .flex_grow(1.)
        .child(item("Add audio track", move || {
            mixer::add_channel(&audio, "audio", "Audio")
        }))
        .child(item("Add instrument track", move || {
            mixer::add_channel(&instrument, "instrument", "Instrument")
        }))
}

pub(super) fn track(
    trigger: impl IntoElement,
    session: &Rc<Session>,
    channel: &Channel,
    rename: Signal<bool>,
    frozen: Option<TrackFreezeMode>,
) -> ContextMenuElement {
    let s = session.clone();
    let id = channel.id.clone();
    let (muted, soloed) = (channel.muted, channel.soloed);
    let v = s.viewport;
    context(trigger, session, Some(&id), |s| s.select_audio_clip(None))
        .flex_shrink_0()
        .child(dynamic(move || {
            let mute = s.clone();
            let mute_id = id.clone();
            let solo = s.clone();
            let solo_id = id.clone();
            let mode = frozen.unwrap_or_else(|| v.freeze_mode(&id));
            let freeze_choice = |label: &str, choice| {
                let id = id.clone();
                toggle(label, mode == choice, move || {
                    v.freeze_modes.update(|m| {
                        m.insert(id.clone(), choice);
                    });
                })
                .role(AccessibilityRole::MenuItemRadio)
                .disabled(frozen.is_some())
            };
            view()
                .child(item("Rename", move || rename.set(true)))
                .child(inspect(&s))
                .child(separator())
                .child(toggle("Mute", muted, move || {
                    mute.edit(Edit::Muted {
                        id: mute_id.clone(),
                        enabled: !muted,
                    })
                }))
                .child(toggle("Solo", soloed, move || {
                    solo.edit(Edit::Soloed {
                        id: solo_id.clone(),
                        enabled: !soloed,
                    })
                }))
                .child(separator())
                .child(
                    text(message("Freeze mode"))
                        .pl(px(26.))
                        .py(px(3.))
                        .text_size(px(11.))
                        .text_color(rgb(palette().subtle)),
                )
                .child(freeze_choice("Pre-fader", TrackFreezeMode::PreFader))
                .child(freeze_choice("Source only", TrackFreezeMode::SourceOnly))
                .child(toggle(
                    "Show freeze button",
                    v.show_freeze.get_untracked(),
                    move || v.toggle_freeze_button(),
                ))
        }))
}
