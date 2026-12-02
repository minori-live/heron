use std::{path::PathBuf, process::ExitCode, rc::Rc, sync::Arc};

use heron_audio_host::editor_platform::APPLICATION_ID;
use nsh_base::button;
use nsh_core::{
    desktop::WindowAttributes,
    element::{self, Scope, desktop},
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
        .title("Heron")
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
    let session = match AudioSession::start() {
        Ok(session) => session,
        Err(error) => {
            eprintln!("Could not start Heron's audio host: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window_audio = Arc::clone(&session);
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let flag = first.as_deref() == Some(std::ffi::OsStr::new("--live"));
    let initial = if flag { args.next() } else { first }.map(PathBuf::from);
    let live = flag
        || initial
            .as_ref()
            .and_then(|p| p.extension()?.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("hrl"));
    let root = platform::Root::new::<Desktop>(move || {
        let audio = Arc::clone(&window_audio);
        let initial = initial.clone();
        WindowProps {
            content: Some(Renderer::new(move |_: &u32| {
                workspace(Arc::clone(&audio), live, initial.clone())
            })),
        }
    });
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
    session.host.close();
    #[cfg(target_os = "linux")]
    let exit: ExitCode = exit.into();
    exit
}

pub fn action(name: impl Into<String>, pressed: impl Fn() + 'static) -> impl IntoElement {
    let name = name.into();
    button()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(5.0))
        .bg(rgb(0x344354))
        .on_press(pressed)
        .child(text(name).text_color(rgb(0xffffff)))
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Live,
    Studio,
    Quit,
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
    live_ready: Signal<bool>,
    pending: Signal<Option<Destination>>,
    switching: Signal<bool>,
    status: Signal<String>,
}

impl Shell {
    fn request(self: &Rc<Self>, goal: Destination) {
        if self.switching.get_untracked() {
            return;
        }
        if self.live.get_untracked() && !self.live_ready.get_untracked() {
            self.status
                .set("Finish the active Live operation and save the show before leaving".into());
        } else if !self.live.get_untracked() {
            self.switching.set(true);
            let shell = self.clone();
            spawn(async move {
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
        spawn(async move {
            let result: Result<(), String> = async {
                shell.editor.release().await?;
                if !shell.live.get_untracked() {
                    shell.studio.release(choice).await?;
                }
                Ok(())
            }
            .await;
            match result {
                Ok(()) => {
                    shell.pending.set(None);
                    shell.status.set(String::new());
                    match goal {
                        Destination::Live => shell.live.set(true),
                        Destination::Studio => shell.live.set(false),
                        Destination::Quit => desktop::quit(),
                    }
                }
                Err(error) => shell.status.set(error),
            }
            shell.switching.set(false);
        });
    }
}

fn workspace(
    session: Arc<AudioSession>,
    initial_live: bool,
    initial: Option<PathBuf>,
) -> impl IntoElement {
    let status = signal(String::new());
    let clock = signal(String::from("00:00.000"));
    let editor = editor::Editor::new(Arc::clone(&session), status);
    let studio = studio::Session::new(Arc::clone(&session), editor.clone(), status);
    session.drive(clock, studio.meters);
    if !initial_live && let Some(path) = &initial {
        studio.open_initial(path.clone());
    }
    let first_live = Rc::new(std::cell::RefCell::new(if initial_live {
        initial
    } else {
        None
    }));
    let live = signal(initial_live);
    let live_ready = signal(true);
    let shell = Rc::new(Shell {
        studio: studio.clone(),
        editor: editor.clone(),
        live,
        live_ready,
        pending: signal(None),
        switching: signal(false),
        status,
    });
    let quit = shell.clone();
    desktop::on_quit_request(move || quit.request(Destination::Quit));
    let quit = shell.clone();
    desktop::current_window().on_close_press(move |_| quit.request(Destination::Quit));
    let switch = shell.clone();
    let dialog = shell.clone();
    let live_audio = Arc::clone(&session);
    let play = studio.clone();
    let stop = Arc::clone(&session);
    let analysis_audio = Arc::clone(&session);
    let main = view()
        .p(px(24.0))
        .gap(px(16.0))
        .bg(rgb(0x19222c))
        .text_color(rgb(0xebeff3))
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
                move || switch.request(target),
            )
        }))
        .child(dynamic(move || {
            dialog.pending.get().map(|goal| {
                let save = dialog.clone();
                let discard = dialog.clone();
                let keep = dialog.clone();
                let cancel = dialog.clone();
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(text("The project has unsaved edits"))
                    .child(action("Save and continue", move || {
                        save.leave(goal, CloseChoice::Save)
                    }))
                    .child(action("Discard edits", move || {
                        discard.leave(goal, CloseChoice::Discard)
                    }))
                    .child(action("Keep for recovery", move || {
                        keep.leave(goal, CloseChoice::Recover)
                    }))
                    .child(action("Cancel", move || cancel.pending.set(None)))
            })
        }))
        .child(when(
            move || !live.get(),
            move || {
                let play = play.clone();
                let stop = Arc::clone(&stop);
                view()
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .child(text("Transport").text_lg())
                            .child(text(move || clock.get()))
                            .child(action("Play", move || play.play()))
                            .child(action("Stop", move || {
                                change_transport(Arc::clone(&stop), "stop", status)
                            })),
                    )
                    .child(studio::panel(studio.clone()))
            },
        ))
        .child(when(
            move || live.get(),
            move || {
                crate::live::panel(
                    Arc::clone(&live_audio),
                    status,
                    first_live.borrow_mut().take(),
                    live_ready,
                )
            },
        ))
        .child(when(
            move || !live.get(),
            move || devices::panel(Arc::clone(&session), status),
        ))
        .child(when(
            move || !live.get(),
            move || editor::panel(editor.clone()),
        ))
        .child(when(
            move || !live.get(),
            move || crate::analysis::panel(Arc::clone(&analysis_audio)),
        ))
        .child(text(move || status.get()));
    scroll().flex_1().bg(rgb(0x19222c)).child(main)
}

fn change_transport(session: Arc<AudioSession>, verb: &'static str, status: Signal<String>) {
    element::spawn(async move {
        status.set(session.transport(verb).await.unwrap_or_else(|error| error));
    });
}
