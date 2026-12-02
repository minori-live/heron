use super::action;
use crate::i18n::{caption, message};
use nsh_core::{element::input, keymap::Keystroke, prelude::*, storage::Storage};
use std::collections::BTreeMap;

const KEY: &str = "keyboard-shortcuts";
pub(crate) const COMMANDS: &[(&str, &str, &str)] = &[
    ("project.new", "New project", "mod+n"),
    ("project.open", "Open…", "mod+o"),
    ("project.save", "Save", "mod+s"),
    ("project.close", "Close project", "mod+w"),
    ("project.settings", "Project settings", "mod+shift+,"),
    ("edit.undo", "Undo", "mod+z"),
    ("edit.redo", "Redo", "mod+shift+z"),
    ("edit.split-at-playhead", "Split at playhead", "mod+e"),
    ("application.preferences", "Settings", "mod+,"),
    ("application.quit", "Quit", ""),
    ("window.close", "Close window", ""),
    ("view.toggle-mixer-dock", "Mixer", "m"),
    (
        "view.toggle-full-screen",
        "Full screen",
        if cfg!(target_os = "macos") {
            "mod+ctrl+f"
        } else {
            "f11"
        },
    ),
    ("transport.toggle-playback", "Play / Stop", "space"),
    ("transport.toggle-loop", "Cycle", "l"),
    ("transport.go-to-start", "Go to start", "home"),
    ("recording.toggle", "Record", "r"),
];
type Overrides = BTreeMap<String, String>;
fn chord(key: &str) -> Result<Keystroke, String> {
    Keystroke::parse_with(key, cfg!(target_os = "macos")).map_err(|e| e.to_string())
}
fn key_for<'a>(values: &'a Overrides, id: &str, default: &'static str) -> &'a str {
    values.get(id).map_or(default, String::as_str)
}
fn validate(values: &Overrides) -> Result<(), String> {
    let mut keys = Vec::new();
    for &(id, label, default) in COMMANDS {
        let value = key_for(values, id, default);
        if value.is_empty() {
            continue;
        }
        let key = chord(value)?;
        if keys.contains(&key) {
            return Err(format!(
                "{} · {}",
                message("Shortcut already assigned"),
                message(label)
            ));
        }
        keys.push(key);
    }
    Ok(())
}
#[derive(Clone, Copy)]
pub(super) struct Bindings(Signal<Overrides>);
impl Bindings {
    pub fn new() -> Self {
        let values = Storage::get_item(KEY)
            .and_then(|s| serde_json::from_str::<Overrides>(&s).ok())
            .or_else(|| crate::preferences::get().keyboard.as_ref().map(legacy))
            .filter(|m| validate(m).is_ok())
            .unwrap_or_default();
        Self(signal(values))
    }
    pub fn get(self, id: &str, default: &'static str) -> String {
        self.0.with(|m| key_for(m, id, default).to_owned())
    }
    pub fn settings(self, status: Signal<String>) -> impl IntoElement {
        let opened = signal(false);
        view()
            .gap_2()
            .child(action("Keyboard shortcuts", move || {
                opened.set(!opened.get_untracked())
            }))
            .child(when(
                move || opened.get(),
                move || {
                    let mut buttons = view().gap_1().child(caption(
                        "Use mod for Command or Ctrl. Leave a shortcut blank to clear it.",
                    ));
                    let mut entries = Vec::new();
                    for &(id, label, default) in COMMANDS {
                        let draft = signal(self.get(id, default));
                        entries.push((id, default, draft));
                        buttons = buttons.child(
                            view()
                                .flex_row()
                                .gap_2()
                                .items_center()
                                .child(caption(label).w(px(185.)))
                                .child(
                                    input()
                                        .label(message(label))
                                        .value(draft)
                                        .w(px(180.))
                                        .bg(rgb(0x344354))
                                        .on_change(move |s: &str| draft.set(s.into())),
                                ),
                        );
                    }
                    let defaults = entries.clone();
                    buttons.child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(action("Restore defaults", move || {
                                for &(_, default, draft) in &defaults {
                                    draft.set(default.into());
                                }
                            }))
                            .child(action("Apply shortcuts", move || {
                                let values = entries
                                    .iter()
                                    .filter_map(|&(id, default, draft)| {
                                        let v = draft.get_untracked().trim().to_lowercase();
                                        (v != default).then(|| (id.to_owned(), v))
                                    })
                                    .collect::<Overrides>();
                                let result = validate(&values)
                                    .and_then(|()| {
                                        serde_json::to_string(&values).map_err(|e| e.to_string())
                                    })
                                    .and_then(|json| {
                                        Storage::set_item(KEY, &json).map_err(|e| e.to_string())
                                    });
                                match result {
                                    Ok(()) => {
                                        self.0.set(values);
                                        opened.set(false);
                                        status.set(String::new());
                                    }
                                    Err(e) => status.set(e),
                                }
                            })),
                    )
                },
            ))
    }
}

fn legacy(source: &serde_json::Value) -> Overrides {
    let mut out = Overrides::new();
    for &(id, _, _) in COMMANDS {
        let Some(v) = source.get(id) else {
            continue;
        };
        if v.is_null() {
            out.insert(id.to_owned(), String::new());
            continue;
        }
        let Some(code) = v["code"].as_str() else {
            continue;
        };
        let key = match code {
            "Comma" => ",",
            "Period" => ".",
            "Slash" => "/",
            "Semicolon" => ";",
            "Quote" => "'",
            "BracketLeft" => "[",
            "BracketRight" => "]",
            "Backslash" => "\\",
            "Minus" => "-",
            "Equal" => "=",
            "Backquote" => "`",
            "ArrowUp" => "up",
            "ArrowDown" => "down",
            "ArrowLeft" => "left",
            "ArrowRight" => "right",
            _ => code
                .strip_prefix("Key")
                .or_else(|| code.strip_prefix("Digit"))
                .unwrap_or(code),
        }
        .to_lowercase();
        let Some(mods) = v["modifiers"].as_array() else {
            continue;
        };
        let Some(mut parts) = mods
            .iter()
            .map(|m| match m.as_str() {
                Some("primary") => Some("mod"),
                Some("control") => Some("ctrl"),
                Some("alt") => Some("alt"),
                Some("shift") => Some("shift"),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        parts.push(&key);
        let key = parts.join("+");
        if chord(&key).is_ok() {
            out.insert(id.to_owned(), key);
        }
    }
    out
}
