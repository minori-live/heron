use super::{CloseChoice, Destination, Shell, is_live_path, shortcuts::COMMANDS};
use crate::{document::Edit, i18n::message, studio::Tab};
use nsh_core::{
    desktop::{MenuRole, WindowMode},
    element::desktop::{self, MenuItem},
    file_dialog::{FileFilter, OpenDialog, SaveDialog},
    prelude::*,
    storage::Storage,
};
use std::{path::PathBuf, rc::Rc};

const RECENT: &str = "recent-native-projects";
pub(super) fn recent_files() -> Signal<Vec<PathBuf>> {
    signal(
        Storage::get_item(RECENT)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
    )
}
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
        self.tab.set(Tab::Arrange);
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
        self.pick_kind(create, self.live.get_untracked());
    }
    pub(super) fn pick_kind(self: &Rc<Self>, create: bool, live: bool) {
        if self.switching.get_untracked() || self.pending.get_untracked().is_some() {
            return;
        }
        let filter = if !create {
            FileFilter::new("Heron", ["hrs", "heron", "hrl"])
        } else if live {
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
                pick_paths(
                    OpenDialog::files()
                        .filter(filter)
                        .title(message("Open a project")),
                )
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
            "help.studio-basics" if self.studio.has_document() && !live => self.tour.open(),
            "help.audio-benchmark" => self.help.set(Some(super::help::Page::Benchmark)),
            "help.effect-chain-graph" => self.help.set(Some(super::help::Page::Graph)),
            "help.plugin-analysis" => self.analysis_open.set(true),
            "application.about" => self.help.set(Some(super::help::Page::About)),
            "project.new" => self.pick(true),
            "project.new-studio" => self.pick_kind(true, false),
            "project.new-live" => self.pick_kind(true, true),
            "project.open" => self.pick(false),
            "project.save" if live => self.live_session.save(),
            "project.save-copy" if live => self.live_session.save_copy(),
            "project.save-copy" if self.studio.has_document() => self.studio.file_edit(true),
            "project.import-audio" if self.studio.has_document() => self.studio.file_edit(false),
            "project.bounce" if self.studio.has_document() => {
                self.tab.set(Tab::Arrange);
                self.studio.panels.export.set(true);
            }
            "project.save" => self.studio.edit(Edit::Save),
            "project.close" => self.request(Destination::Close),
            "application.quit" | "window.close" => self.request(Destination::Quit),
            "project.settings" if !live && self.studio.has_document() => {
                self.tab.set(Tab::ProjectSettings)
            }
            "application.preferences" => self.tab.set(Tab::Settings),
            "view.toggle-mixer-dock" if live => self.live_session.toggle_mixer(),
            "view.toggle-mixer-dock" if !live => {
                let dock = self.studio.panels.dock;
                dock.set(
                    (dock.get_untracked() != Some(crate::studio::Dock::Mixer))
                        .then_some(crate::studio::Dock::Mixer),
                );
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
        let recent = self.recent;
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
            let mut help = Vec::new();
            let live = shell.live.get();
            let editing_studio =
                !live && shell.tab.get() == Tab::Arrange && shell.studio.current_path().is_some();
            for &(id, label, default) in COMMANDS {
                // NSH adds the desktop's standard Quit item itself.
                if id == "application.quit" && shell.shortcuts.get(id, default).is_empty() {
                    continue;
                }
                let clip_command = matches!(
                    id,
                    "edit.cut"
                        | "edit.copy"
                        | "edit.paste"
                        | "edit.select-all"
                        | "edit.delete"
                        | "edit.duplicate"
                );
                if clip_command && !editing_studio {
                    continue;
                }
                let studio_only = id.starts_with("transport.")
                    || matches!(
                        id,
                        "recording.toggle"
                            | "edit.split-at-playhead"
                            | "project.import-audio"
                            | "project.bounce"
                            | "project.settings"
                    );
                if (live || shell.studio.current_path().is_none()) && studio_only {
                    continue;
                }
                let route = shell.clone();
                let item = shell
                    .shortcuts
                    .item(id, label, default, move || route.command(id));
                if id.starts_with("help.") || id == "application.about" {
                    help.push(item.disabled(id == "help.studio-basics" && !editing_studio));
                } else if id.starts_with("edit.") || id == "application.preferences" {
                    edit.push(item);
                } else if id.starts_with("view.") {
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
            let text_actions = [
                MenuRole::Undo,
                MenuRole::Redo,
                MenuRole::Cut,
                MenuRole::Copy,
                MenuRole::Paste,
                MenuRole::SelectAll,
            ]
            .into_iter()
            .map(MenuItem::role)
            .collect::<Vec<_>>();
            edit.push(MenuItem::separator());
            if editing_studio {
                edit.push(MenuItem::submenu(message("Text"), text_actions));
            } else {
                edit.extend(text_actions);
            }
            if editing_studio {
                let panels = shell.studio.panels;
                let count_in = shell.studio.count_in;
                view.push(
                    MenuItem::new(message("Inspector"))
                        .checked(panels.inspector.get())
                        .on_select(move || panels.inspector.update(|open| *open = !*open)),
                );
                transport.push(
                    MenuItem::new(message("Count-in"))
                        .checked(count_in.get())
                        .on_select(move || count_in.update(|enabled| *enabled = !*enabled)),
                );
            }
            if !transport.is_empty() {
                view.push(MenuItem::submenu(message("Transport"), transport));
            }
            let menus = vec![
                MenuItem::submenu(message("File"), file),
                MenuItem::submenu(message("Edit"), edit),
                MenuItem::submenu(message("View"), view),
                MenuItem::submenu(message("Help"), help),
            ];
            desktop::set_application_menu(menus);
        });
    }
}
