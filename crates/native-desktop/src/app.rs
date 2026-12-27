use std::{path::PathBuf, process::ExitCode, rc::Rc, sync::Arc};

use heron_audio_host::editor_platform::APPLICATION_ID;

use nsh_core::{desktop::WindowAttributes, element::desktop, prelude::*};
#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(windows)]
use nsh_platform_windows as platform;

use crate::{audio::AudioSession, editor, studio};
mod appearance;
mod benchmark;
pub(crate) mod catalog;
mod chrome;
mod commands;
pub(crate) mod dialog;
mod effect_graph;
mod help;
mod performance;
mod project_settings;
mod runtime_settings;
mod settings;
mod shortcuts;
mod surface;
mod tour;
mod welcome;
pub(crate) use settings::{form_row, settings_choice};
pub(crate) use shortcuts::COMMANDS;

pub(crate) fn window_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    let mut bar = nsh_core::desktop::TitleBarOptions::default();
    bar.style = nsh_core::desktop::TitleBarStyle::Hidden;
    bar.height = Some(px(38.));
    attrs.title_bar = Some(bar);
    attrs
}
pub(crate) fn auxiliary_titlebar(label: &'static str) -> impl IntoElement {
    view()
        .h(px(38.))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .gap(px(7.))
        .bg(|| rgb(heron_native_ui::palette().surface))
        .border_b_1()
        .border_color(|| rgb(heron_native_ui::palette().border))
        .style_with(|s| {
            let edge = desktop::title_bar();
            s.pl(px(edge.left.0.max(9.))).pr(px(edge.right.0))
        })
        .child(heron_native_ui::brand::logo(15.))
        .child(
            text("Heron")
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(|| rgb(heron_native_ui::palette().action)),
        )
        .child(
            view()
                .h_full()
                .flex_1()
                .justify_center()
                .items_center()
                .window_drag(true)
                .child(text(move || crate::i18n::message(label)).text_size(px(12.))),
        )
        .child(chrome::window_controls())
}
pub fn run() -> ExitCode {
    #[cfg(target_os = "linux")]
    if std::env::var_os("GDK_BACKEND").is_none() {
        // VST3 and CLAP embed their Linux editors into X11 windows; prefer
        // XWayland on a Wayland desktop that provides it.
        platform::gtk4::gdk::set_allowed_backends("x11,*");
    }
    let diagnostics = crate::diagnostics::Diagnostics::start();
    let session = match AudioSession::start() {
        Ok(session) => session,
        Err(error) => {
            eprintln!("Could not start Heron's audio host: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window_audio = Arc::clone(&session);
    let handoff = crate::updates::Handoff::default();
    let window_handoff = handoff.clone();
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let flag = first.as_deref() == Some(std::ffi::OsStr::new("--live"));
    let initial = if flag { args.next() } else { first }.map(PathBuf::from);
    let live = flag || initial.as_deref().is_some_and(is_live_path);
    let launch = surface::Launch {
        audio: window_audio,
        diagnostics,
        live,
        initial,
        handoff: window_handoff,
    };
    platform::set_ui_sets(surface::registries(launch));
    let bundle = surface::bundle();
    let options = platform::AppOptions {
        app_id: APPLICATION_ID.into(),
        title: "Heron".into(),
        size: (1120, 740),
        ..Default::default()
    };
    #[cfg(windows)]
    let exit = crate::windows::run(bundle, options);
    #[cfg(not(windows))]
    let exit = platform::run_app(platform::AppSource::Bundle(bundle), options);
    if handoff.armed() {
        if let Err(error) = handoff.finish(session.host.close_and_wait().map_err(|e| e.to_string()))
        {
            eprintln!("Native update failed: {error}");
            return ExitCode::FAILURE;
        }
    } else {
        session.host.close();
    }
    #[cfg(target_os = "linux")]
    let exit: ExitCode = exit.into();
    exit
}

pub fn action(
    name: impl Into<crate::i18n::Label>,
    pressed: impl Fn() + 'static,
) -> impl IntoElement {
    let name = name.into();
    heron_native_ui::control(move || name.text(), pressed)
}

#[derive(Clone, PartialEq)]
enum Destination {
    Close,
    Restart,
    Quit,
    Install,
    Open(PathBuf),
    Create(PathBuf),
}
#[derive(Clone, Copy, PartialEq)]
pub enum CloseChoice {
    Save,
    Recover,
    Discard,
}

struct Shell {
    help: Signal<Option<help::Page>>,
    tour: tour::Tour,
    shortcuts: shortcuts::Bindings,
    recent: Signal<Vec<PathBuf>>,
    tab: Signal<studio::Tab>,
    studio: Rc<studio::Session>,
    editor: Rc<editor::Editor>,
    live: Signal<bool>,
    live_session: Rc<crate::live::Session>,
    live_ready: Signal<bool>,
    pending: Signal<Option<Destination>>,
    switching: Signal<bool>,
    status: Signal<String>,
    updates: Option<Rc<crate::updates::Updates>>,
    analysis_busy: Signal<bool>,
    analysis_open: Signal<bool>,
    live_open: Signal<bool>,
    recovering_device: Signal<bool>,
}

impl Shell {
    fn update_idle(&self) -> bool {
        self.studio.update_idle()
            && !self.recovering_device.get_untracked()
            && !self.analysis_busy.get_untracked()
            && (!self.live.get_untracked() || self.live_ready.get_untracked())
    }
    fn request(self: &Rc<Self>, goal: Destination) {
        if self.switching.get_untracked() || self.pending.get_untracked().is_some() {
            return;
        }
        if let Destination::Open(path) = &goal
            && self.current_path().as_ref() == Some(path)
        {
            return;
        }
        if goal == Destination::Install
            && (!self.update_idle() || self.live.get_untracked() && self.live_open.get_untracked())
        {
            self.status.set(crate::i18n::message(
                "Stop audio and close the Live show before installing",
            ));
            return;
        }
        if self.live.get_untracked() && !self.live_ready.get_untracked() {
            self.status
                .set(crate::i18n::message("Stop Perform before closing the show"));
        } else if self.live.get_untracked() && self.live_session.dirty() {
            self.pending.set(Some(goal));
        } else if !self.live.get_untracked() {
            self.switching.set(true);
            let shell = self.clone();
            self.studio.tasks.spawn(async move {
                let dirty = shell.studio.dirty().await;
                shell.switching.set(false);
                match dirty {
                    Ok(true) => shell.pending.set(Some(goal)),
                    Ok(false) => shell.clean_transition(goal),
                    Err(error) => shell.status.set(error),
                }
            });
        } else {
            self.clean_transition(goal);
        }
    }

    fn leave(self: &Rc<Self>, goal: Destination, choice: CloseChoice) {
        if self.switching.get_untracked() {
            return;
        }
        self.switching.set(true);
        let shell = self.clone();
        self.studio.tasks.spawn(async move {
            let result: Result<(), String> = async {
                if goal == Destination::Install && !shell.update_idle() {
                    return Err(crate::i18n::message("Stop audio before installing"));
                }
                shell.editor.release().await?;
                if shell.live.get_untracked() {
                    shell.live_session.release(choice).await?;
                } else {
                    shell.studio.release(choice).await?;
                }
                if goal == Destination::Install {
                    if !shell.update_idle()
                        || shell.studio.has_document()
                        || shell.live.get_untracked() && shell.live_open.get_untracked()
                    {
                        return Err(crate::i18n::message(
                            "Stop audio and close the project before installing",
                        ));
                    }
                    shell
                        .updates
                        .as_ref()
                        .ok_or("The update is not ready")?
                        .arm()?;
                }
                Ok(())
            }
            .await;
            match result {
                Ok(()) => {
                    shell.tab.set(studio::Tab::Arrange);
                    shell.pending.set(None);
                    shell.status.set(String::new());
                    match goal {
                        Destination::Close => {}
                        Destination::Quit | Destination::Restart | Destination::Install => {
                            if goal == Destination::Restart {
                                crate::RESTART.store(true, std::sync::atomic::Ordering::Release);
                            }
                            desktop::quit();
                            return;
                        }
                        Destination::Open(path) => shell.load(path, false),
                        Destination::Create(path) => shell.load(path, true),
                    }
                }
                Err(error) => shell.status.set(error),
            }
            shell.switching.set(false);
        });
    }
}

fn is_live_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("hrl"))
}
