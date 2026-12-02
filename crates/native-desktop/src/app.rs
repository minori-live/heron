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

pub(crate) fn document_menu(
    open: impl Fn() + Clone + 'static,
    save: impl Fn() + Clone + 'static,
    undo: impl Fn() + Clone + 'static,
    redo: impl Fn() + Clone + 'static,
    transport: Option<desktop::MenuItem>,
) {
    use crate::i18n::message;
    use desktop::MenuItem;
    use nsh_core::desktop::MenuRole;
    effect(move || {
        let mut menus = vec![
            MenuItem::submenu(
                message("File"),
                [
                    MenuItem::new(message("Open…"))
                        .shortcut("mod+o")
                        .on_select(open.clone()),
                    MenuItem::new(message("Save"))
                        .shortcut("mod+s")
                        .on_select(save.clone()),
                ],
            ),
            MenuItem::submenu(
                message("Edit"),
                [
                    MenuItem::new(message("Undo"))
                        .shortcut("mod+z")
                        .on_select(undo.clone()),
                    MenuItem::new(message("Redo"))
                        .shortcut("mod+shift+z")
                        .on_select(redo.clone()),
                    MenuItem::separator(),
                    MenuItem::role(MenuRole::Cut),
                    MenuItem::role(MenuRole::Copy),
                    MenuItem::role(MenuRole::Paste),
                    MenuItem::role(MenuRole::SelectAll),
                ],
            ),
        ];
        if let Some(transport) = transport.clone() {
            menus.push(MenuItem::submenu(
                message("Transport"),
                [transport.label(message("Play / Stop"))],
            ));
        }
        desktop::set_application_menu(menus);
    });
}

#[derive(Clone, PartialEq)]
enum Destination {
    Live,
    Studio,
    Quit,
    Install,
    Open(PathBuf),
}
#[derive(Clone, Copy, PartialEq)]
pub enum CloseChoice {
    Save,
    Recover,
    Discard,
}

struct Shell {
    studio: Rc<studio::Session>,
    editor: Rc<editor::Editor>,
    live: Signal<bool>,
    live_path: Signal<Option<PathBuf>>,
    live_ready: Signal<bool>,
    pending: Signal<Option<Destination>>,
    switching: Signal<bool>,
    status: Signal<String>,
    updates: Option<Rc<crate::updates::Updates>>,
    analysis_busy: Signal<bool>,
    live_open: Signal<bool>,
}

impl Shell {
    fn update_idle(&self) -> bool {
        self.studio.update_idle()
            && !self.analysis_busy.get_untracked()
            && (!self.live.get_untracked() || self.live_ready.get_untracked())
    }
    fn request(self: &Rc<Self>, goal: Destination) {
        if self.switching.get_untracked() || self.pending.get_untracked().is_some() {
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
            self.status.set(crate::i18n::message(
                "Finish the active Live operation and save the show before leaving",
            ));
        } else if !self.live.get_untracked() {
            self.switching.set(true);
            let shell = self.clone();
            self.studio.tasks.spawn(async move {
                let dirty = shell.studio.dirty().await;
                shell.switching.set(false);
                match dirty {
                    Ok(true) => shell.pending.set(Some(goal)),
                    Ok(false) => shell.leave(goal, CloseChoice::Recover),
                    Err(error) => shell.status.set(error),
                }
            });
        } else {
            self.leave(goal, CloseChoice::Recover);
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
                if !shell.live.get_untracked() {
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
                    shell.pending.set(None);
                    shell.status.set(String::new());
                    match goal {
                        Destination::Live => {
                            shell.live_path.set(None);
                            shell.live.set(true);
                        }
                        Destination::Studio => shell.live.set(false),
                        Destination::Quit | Destination::Install => {
                            desktop::quit();
                            return;
                        }
                        Destination::Open(path) => {
                            if is_live_path(&path) {
                                shell.live_path.set(Some(path));
                                shell.live.set(true);
                            } else {
                                shell.live.set(false);
                                shell.studio.open_initial(path);
                            }
                        }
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
        studio.open_initial(path.clone());
    }
    let live_path = signal(if initial_live { initial } else { None });
    let live = signal(initial_live);
    let live_ready = signal(true);
    let live_open = signal(false);
    let analysis_busy = signal(false);
    let shell = Rc::new(Shell {
        studio: studio.clone(),
        editor: editor.clone(),
        live,
        live_path,
        live_ready,
        pending: signal(None),
        switching: signal(false),
        status,
        updates: crate::updates::Updates::eligible(handoff),
        analysis_busy,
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
    let dialog = shell.clone();
    let live_audio = Arc::clone(&session);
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
    let main = view()
        .disabled(move || switching.get())
        .p(px(24.0))
        .gap(px(16.0))
        .bg(rgb(0x19222c))
        .text_color(rgb(0xebeff3))
        .child(menu_bar().title_class("px-2"))
        .child(crate::i18n::preferences(status))
        .child(diagnostics.preferences(status))
        .child(updates)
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
        }))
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
        .child(when(
            move || !live.get(),
            move || {
                let play = play.clone();
                let stop = stop.clone();
                view()
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .child(crate::i18n::caption("Transport").text_lg())
                            .child(text(move || clock.get()))
                            .child(action("Play", move || play.play()))
                            .child(action("Stop", move || stop.stop_transport())),
                    )
                    .child(studio::panel(studio.clone()))
            },
        ))
        .child(when(
            move || live.get(),
            move || {
                let audio = Arc::clone(&live_audio);
                dynamic(move || {
                    crate::live::panel(
                        Arc::clone(&audio),
                        status,
                        live_path.get(),
                        live_ready,
                        live_open,
                    )
                })
            },
        ))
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
        ))
        .child(text(move || status.get()));
    // Size the scroll viewport independently of its content. NSH culls
    // scroll descendants on Windows when a flex-only viewport starts at zero.
    scroll()
        .style_with(|style| {
            let bounds = window();
            style.w(bounds.width).h(bounds.height)
        })
        .bg(rgb(0x19222c))
        .child(main)
}
