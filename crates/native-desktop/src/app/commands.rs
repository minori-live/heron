use super::{CloseChoice, Destination, Shell, is_live_path, shortcuts::COMMANDS};
use crate::{document::Edit, i18n::message, studio::Tab};
use nsh_core::{
    desktop::{MenuRole, WindowMode},
    element::desktop::{self, MenuItem},
    file_dialog::{FileFilter, OpenDialog, SaveDialog},
    keymap::When,
    prelude::*,
    storage::Storage,
};
use std::{path::PathBuf, rc::Rc};

const RECENT: &str = "recent-native-projects";
impl Shell {
    pub(super) fn current_path(&self) -> Option<PathBuf> {
        if self.live.get() {
            self.live_session.current_path()
        } else {
            self.studio.current_path()
        }
    }
    pub(super) fn load(&self, path: PathBuf, create: bool) {
        let live = is_live_path(&path);
        self.live.set(live);
        if live {
            self.live_session.open_initial(path, create);
        } else {
            self.studio.open_initial(path, create);
        }
    }
    /// Within one workspace the document service opens its candidate before retiring the existing one.
    pub(super) fn clean_transition(self: &Rc<Self>, goal: Destination) {
        match goal {
            Destination::Open(path) if is_live_path(&path) == self.live.get_untracked() => {
                self.load(path, false)
            }
            Destination::Create(path) if is_live_path(&path) == self.live.get_untracked() => {
                self.load(path, true)
            }
            _ => self.leave(goal, CloseChoice::Recover),
        }
    }
    pub(super) fn pick(self: &Rc<Self>, create: bool) {
        if self.switching.get_untracked() || self.pending.get_untracked().is_some() {
            return;
        }
        let live = self.live.get_untracked();
        let filter = if live {
            FileFilter::new("Heron Live", ["hrl"])
        } else {
            FileFilter::new("Heron Studio", ["hrs", "heron"])
        };
        self.switching.set(true);
        let shell = self.clone();
        self.studio.tasks.spawn(async move {
            let result = if create {
                pick_save_path(
                    SaveDialog::new()
                        .filter(filter)
                        .file_name(if live { "Untitled.hrl" } else { "Untitled.hrs" })
                        .title(message(if live {
                            "New Live document"
                        } else {
                            "New Studio project"
                        })),
                )
                .await
            } else {
                pick_paths(OpenDialog::files().filter(filter).title(message(if live {
                    "Open Live document"
                } else {
                    "Open Studio project"
                })))
                .await
                .map(|v| v.and_then(|paths| paths.into_iter().next()))
            };
            shell.switching.set(false);
            match result {
                Ok(Some(mut p)) if create => {
                    if p.extension().is_none() {
                        p.set_extension(if live { "hrl" } else { "hrs" });
                    }
                    if p.exists() {
                        shell.status.set(message("Choose a new file name"));
                        return;
                    }
                    if is_live_path(&p) != live {
                        shell.status.set(message(
                            "Choose the project file extension for this workspace",
                        ));
                        return;
                    }
                    shell.request(Destination::Create(p));
                }
                Ok(Some(p)) => shell.request(Destination::Open(p)),
                Ok(None) => {}
                Err(e) => shell.status.set(e),
            }
        });
    }
    pub(super) fn command(self: &Rc<Self>, id: &str) {
        if self.switching.get_untracked() || self.pending.get_untracked().is_some() {
            return;
        }
        let live = self.live.get_untracked();
        match id {
            "project.new" => self.pick(true),
            "project.open" => self.pick(false),
            "project.save" if live => self.live_session.save(),
            "project.save" => self.studio.edit(Edit::Save),
            "project.close" => self.request(Destination::Close),
            "application.quit" | "window.close" => self.request(Destination::Quit),
            "project.settings" | "application.preferences" => self.tab.set(Tab::Settings),
            "view.toggle-mixer-dock" if !live => {
                self.tab.set(if self.tab.get_untracked() == Tab::Mixer {
                    Tab::Arrange
                } else {
                    Tab::Mixer
                })
            }
            "view.toggle-full-screen" => {
                let window = desktop::current_window();
                let full = window
                    .state()
                    .is_some_and(|w| w.mode == WindowMode::FullScreen);
                window.set_mode(if full {
                    WindowMode::Normal
                } else {
                    WindowMode::FullScreen
                });
            }
            "edit.undo" | "edit.redo" if live => self.live_session.history(id == "edit.redo"),
            "edit.undo" => self.studio.edit(Edit::Undo),
            "edit.redo" => self.studio.edit(Edit::Redo),
            _ if !live => self.studio.perform_command(id),
            _ => {}
        }
    }
    pub(super) fn install_menu(self: &Rc<Self>) {
        let recent = signal(
            Storage::get_item(RECENT)
                .and_then(|s| serde_json::from_str::<Vec<PathBuf>>(&s).ok())
                .unwrap_or_default(),
        );
        let shell = self.clone();
        effect(move || {
            let Some(path) = shell.current_path() else {
                return;
            };
            let mut files = recent.get_untracked();
            if files.first() == Some(&path) {
                return;
            }
            files.retain(|f| f != &path);
            files.insert(0, path);
            files.truncate(12);
            if let Ok(data) = serde_json::to_string(&files) {
                let _ = Storage::set_item(RECENT, &data);
            }
            recent.set(files);
        });
        let shell = self.clone();
        effect(move || {
            let mut file = Vec::new();
            let mut edit = Vec::new();
            let mut view = Vec::new();
            let mut transport = Vec::new();
            let live = shell.live.get();
            for &(id, label, default) in COMMANDS {
                let studio_only = id.starts_with("transport.")
                    || matches!(
                        id,
                        "recording.toggle" | "edit.split-at-playhead" | "view.toggle-mixer-dock"
                    );
                if live && studio_only {
                    continue;
                }
                let key = shell.shortcuts.get(id, default);
                let route = shell.clone();
                let mut item = MenuItem::new(message(label)).on_select(move || route.command(id));
                if !key.is_empty() {
                    item = item.shortcut(&key);
                    if studio_only {
                        item = item.shortcut_when(When::NotEditing);
                    }
                }
                if id.starts_with("edit.") {
                    edit.push(item);
                } else if id.starts_with("view.") || id == "application.preferences" {
                    view.push(item);
                } else if id.starts_with("transport.") || id == "recording.toggle" {
                    transport.push(item);
                } else {
                    file.push(item);
                }
                if id == "project.open" && !recent.get().is_empty() {
                    let choices = recent
                        .get()
                        .into_iter()
                        .map(|path| {
                            let shell = shell.clone();
                            MenuItem::new(path.display().to_string())
                                .on_select(move || shell.request(Destination::Open(path.clone())))
                        })
                        .collect::<Vec<_>>();
                    file.push(MenuItem::submenu(message("Open recent"), choices));
                }
            }
            edit.push(MenuItem::separator());
            edit.extend(
                [
                    MenuRole::Cut,
                    MenuRole::Copy,
                    MenuRole::Paste,
                    MenuRole::SelectAll,
                ]
                .into_iter()
                .map(MenuItem::role),
            );
            let mut menus = vec![
                MenuItem::submenu(message("File"), file),
                MenuItem::submenu(message("Edit"), edit),
                MenuItem::submenu(message("View"), view),
            ];
            if !transport.is_empty() {
                menus.push(MenuItem::submenu(message("Transport"), transport));
            }
            desktop::set_application_menu(menus);
        });
    }
}
