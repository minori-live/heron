use std::{path::PathBuf, process::ExitCode, rc::Rc, sync::Arc};

use heron_audio_host::editor_platform::APPLICATION_ID;
use nsh_base::{button, menu_bar};
use nsh_core::{
    desktop::WindowAttributes,
    element::{Scope, desktop},
    prelude::*,
};
#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(windows)]
use nsh_platform_windows as platform;

use crate::{audio::AudioSession, devices, editor, studio};
mod commands;
mod shortcuts;
pub(crate) use shortcuts::COMMANDS;

#[derive(Clone, PartialEq, Props)]
struct WindowProps {
    content: Option<Renderer<u32>>,
}

#[component]
fn Desktop(props: WindowProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    #[cfg(windows)]
    {
        desktop::current_window().set(attrs);
        view()
            .flex_1()
            .child(props.content.map(|content| content.render("desktop", 0)))
    }
    #[cfg(not(windows))]
    desktop::window()
        .id("workspace")
        .title(crate::i18n::message("Heron"))
        .default_size(size(px(1120.), px(740.)))
        .attributes(attrs)
        .content(move || {
            view().flex_1().child(
                props
                    .content
                    .clone()
                    .map(|content| content.render("desktop", 0)),
            )
        })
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
    let root = platform::Root::new::<Desktop>(move || {
        let diagnostics = Arc::clone(&diagnostics);
        let audio = Arc::clone(&window_audio);
        let initial = initial.clone();
        let handoff = window_handoff.clone();
        WindowProps {
            content: Some(Renderer::new(move |_: &u32| {
                workspace(
                    Arc::clone(&audio),
                    live,
                    initial.clone(),
                    handoff.clone(),
                    Arc::clone(&diagnostics),
                )
            })),
        }
    })
    .app_id(APPLICATION_ID);
    let options = platform::AppOptions {
        app_id: APPLICATION_ID.into(),
        title: "Heron".into(),
        size: (1120, 740),
        ..Default::default()
    };
    #[cfg(windows)]
    let exit = crate::windows::run(root, options);
    #[cfg(not(windows))]
    let exit = platform::run_app(platform::AppSource::Rust(root), options);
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
    button()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(5.0))
        .bg(rgb(0x344354))
        .on_press(pressed)
        .child(text(move || name.text()).text_color(rgb(0xffffff)))
}

#[derive(Clone, PartialEq)]
enum Destination {
    Live,
    Studio,
    Close,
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
    shortcuts: shortcuts::Bindings,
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
                        Destination::Live => {
                            shell.live.set(true);
                        }
                        Destination::Studio => shell.live.set(false),
                        Destination::Close => {}
                        Destination::Quit | Destination::Install => {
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

fn workspace(
    session: Arc<AudioSession>,
    initial_live: bool,
    initial: Option<PathBuf>,
    handoff: crate::updates::Handoff,
    diagnostics: Arc<crate::diagnostics::Diagnostics>,
) -> impl IntoElement {
    let status = signal(String::new());
    crate::i18n::restore();
    let clock = signal(String::from("00:00.000"));
    let editor = editor::Editor::new(Arc::clone(&session), status);
    let studio = studio::Session::new(Arc::clone(&session), editor.clone(), status);
    session.drive(clock, studio.meters);
    if !initial_live && let Some(path) = &initial {
        studio.open_initial(path.clone(), false);
    }
    let live = signal(initial_live);
    let tab = signal(studio::Tab::Arrange);
    let live_ready = signal(true);
    let live_open = signal(false);
    let live_session = crate::live::session(Arc::clone(&session), status, live_ready, live_open);
    if initial_live && let Some(path) = initial {
        live_session.open_initial(path, false);
    }
    let analysis_busy = signal(false);
    let recovering_device = signal(false);
    let recovery = crate::device_recovery::panel(
        session.clone(),
        studio.clone(),
        live,
        live_session.clone(),
        recovering_device,
        status,
    );
    let shell = Rc::new(Shell {
        shortcuts: shortcuts::Bindings::new(),
        tab,
        studio: studio.clone(),
        editor: editor.clone(),
        live,
        live_session: live_session.clone(),
        live_ready,
        pending: signal(None),
        switching: signal(false),
        status,
        updates: crate::updates::Updates::eligible(handoff),
        analysis_busy,
        recovering_device,
        live_open,
    });
    let quit = shell.clone();
    desktop::on_quit_request(move || quit.request(Destination::Quit));
    let quit = shell.clone();
    desktop::current_window().on_close_press(move |_| quit.request(Destination::Quit));
    let files = shell.clone();
    spawn(async move {
        loop {
            let paths = next_open_files().await;
            for path in paths {
                while files.switching.get_untracked() || files.pending.get_untracked().is_some() {
                    timer(std::time::Duration::from_millis(50)).await;
                }
                files.request(Destination::Open(path));
            }
        }
    });
    let switch = shell.clone();
    shell.install_menu();
    let keys = shell.clone();
    let midi_controls = studio::midi_control::panel(
        studio.clone(),
        live,
        tab,
        Rc::new(move |id| keys.command(id)),
    );
    let files = Rc::downgrade(&shell);
    let choose: Rc<dyn Fn(bool)> = Rc::new(move |create| {
        if let Some(shell) = files.upgrade() {
            shell.pick(create)
        }
    });
    let choose_live = choose.clone();
    let dialog = shell.clone();
    let play = studio.clone();
    let stop = studio.clone();
    let device_studio = studio.clone();
    let analysis_audio = Arc::clone(&session);
    let updates = shell.updates.as_ref().map(|u| {
        let idle = Rc::downgrade(&shell);
        let request = Rc::downgrade(&shell);
        u.panel(
            move || idle.upgrade().is_some_and(|s| s.update_idle()),
            move || {
                if let Some(s) = request.upgrade() {
                    s.request(Destination::Install)
                }
            },
        )
    });
    let switching = shell.switching;
    let compact = || window().width.0 < 820.;
    let menu = view()
        .h(px(44.))
        .px(px(16.))
        .flex_row()
        .items_center()
        .gap_2()
        .child(view().flex_1().child(menu_bar().title_class("px-2")))
        .child(dynamic(move || {
            let target = if live.get() {
                Destination::Studio
            } else {
                Destination::Live
            };
            let switch = switch.clone();
            action(
                if target == Destination::Studio {
                    "Switch to Studio"
                } else {
                    "Switch to Live"
                },
                move || switch.request(target.clone()),
            )
        }));
    let navigation = view()
        .style_with(move |style| {
            if compact() {
                style.h(px(88.)).gap_1()
            } else {
                style.h(px(48.)).flex_row().items_center()
            }
        })
        .px(px(16.))
        .gap_2()
        .child(studio::navigation(tab, live))
        .child(when(
            move || !live.get(),
            move || {
                let play = play.clone();
                let stop = stop.clone();
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text(move || clock.get()).px(px(12.)))
                    .child(action("Play", move || play.play()))
                    .child(action("Stop", move || stop.stop_transport()))
            },
        ));
    let settings = view()
        .gap_2()
        .style_with(move |s| {
            if tab.get() == studio::Tab::Settings {
                s
            } else {
                s.hidden()
            }
        })
        .child(crate::i18n::preferences(status))
        .child(shell.shortcuts.settings(status))
        .child(midi_controls)
        .child(diagnostics.preferences(status))
        .child(updates)
        .child(when(
            move || !live.get(),
            move || devices::panel(Arc::clone(&session), device_studio.clone(), status),
        ))
        .child(when(
            move || !live.get(),
            move || editor::panel(editor.clone()),
        ))
        .child(when(
            move || !live.get(),
            move || crate::analysis::panel(Arc::clone(&analysis_audio), analysis_busy),
        ));
    let main = view()
        .px(px(16.))
        .py(px(10.))
        .gap(px(10.))
        .child(recovery)
        .child(dynamic(move || {
            dialog.pending.get().map(|goal| {
                let save = dialog.clone();
                let discard = dialog.clone();
                let keep = dialog.clone();
                let cancel = dialog.clone();
                let save_goal = goal.clone();
                let discard_goal = goal.clone();
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(crate::i18n::caption("The project has unsaved edits"))
                    .child(action("Save and continue", move || {
                        save.leave(save_goal.clone(), CloseChoice::Save)
                    }))
                    .child(action("Discard edits", move || {
                        discard.leave(discard_goal.clone(), CloseChoice::Discard)
                    }))
                    .child(action("Keep for recovery", move || {
                        keep.leave(goal.clone(), CloseChoice::Recover)
                    }))
                    .child(action("Cancel", move || cancel.pending.set(None)))
            })
        }))
        .child(text(move || status.get()).style_with(move |s| {
            if status.get().is_empty() {
                s.hidden()
            } else {
                s
            }
        }))
        .child(when(
            move || !live.get(),
            move || studio::panel(studio.clone(), tab, choose.clone()),
        ))
        .child(when(
            move || live.get(),
            move || {
                view()
                    .style_with(move |s| {
                        if tab.get() == studio::Tab::Settings {
                            s.hidden()
                        } else {
                            s
                        }
                    })
                    .child(crate::live::panel(
                        live_session.clone(),
                        choose_live.clone(),
                    ))
            },
        ))
        .child(settings);
    let viewport = element_ref();
    let reset = viewport;
    let pending = shell.pending;
    effect(move || {
        let _ = (tab.get(), live.get(), pending.get());
        reset.scroll_to(point(px(0.), px(0.)), false);
    });
    view()
        .bg(rgb(0x19222c))
        .text_color(rgb(0xebeff3))
        .disabled(move || switching.get())
        .child(menu)
        .child(navigation)
        .child(
            scroll()
                .element_ref(&viewport)
                .style_with(move |style| {
                    let bounds = window();
                    let header = if compact() { 132. } else { 92. };
                    style
                        .w(bounds.width)
                        .h(px((bounds.height.0 - header).max(1.)))
                })
                .child(main),
        )
}
