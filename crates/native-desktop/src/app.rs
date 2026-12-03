use std::{path::PathBuf, process::ExitCode, rc::Rc, sync::Arc};

use heron_audio_host::editor_platform::APPLICATION_ID;
use nsh_base::menu_bar;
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

use crate::{audio::AudioSession, editor, studio};
mod appearance;
mod benchmark;
pub(crate) mod catalog;
mod chrome;
mod commands;
mod effect_graph;
mod help;
mod performance;
mod project_settings;
mod runtime_settings;
mod settings;
mod shortcuts;
mod tour;
mod welcome;
pub(crate) use shortcuts::COMMANDS;

#[derive(Clone, PartialEq, Props)]
struct WindowProps {
    content: Option<Renderer<u32>>,
}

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
#[component]
fn Desktop(props: WindowProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let mut attrs = window_attributes();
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

fn workspace(
    session: Arc<AudioSession>,
    initial_live: bool,
    initial: Option<PathBuf>,
    handoff: crate::updates::Handoff,
    diagnostics: Arc<crate::diagnostics::Diagnostics>,
) -> impl IntoElement {
    let status = signal(String::new());
    crate::i18n::restore();
    heron_native_ui::brand::register_fonts();
    let appearance = welcome::restore_appearance();
    let onboarded =
        signal(nsh_core::storage::Storage::get_item("welcome-complete").as_deref() == Some("true"));
    let clock = signal(String::from("00:00.000"));
    let editor = editor::Editor::new(Arc::clone(&session), status);
    let studio = studio::Session::new(Arc::clone(&session), editor.clone(), status);
    let transport = signal(0);
    let status_runtime = signal(None::<heron_dsp_runtime::protocol::AudioRuntime>);
    let monitor = session.clone();
    spawn(async move {
        loop {
            if let Ok(heron_dsp_runtime::protocol::ControlResult::AudioRuntime { runtime }) =
                monitor
                    .request(heron_dsp_runtime::protocol::ControlCommand::AudioEngineSnapshot)
                    .await
                && status_runtime.with_untracked(|old| old.as_ref() != Some(&runtime))
            {
                status_runtime.set(Some(runtime));
            }
            timer(std::time::Duration::from_millis(750)).await;
        }
    });
    session.drive(clock, studio.meters, transport);
    let ruler = studio.clone();
    effect(move || {
        clock.get();
        let frame = ruler.displayed_frame();
        if ruler.playhead.get_untracked() != frame {
            ruler.playhead.set(frame);
        }
    });
    if !initial_live && let Some(path) = &initial {
        studio.open_initial(path.clone(), false);
    }
    let live = signal(initial_live);
    let tab = signal(studio::Tab::Arrange);
    let live_ready = signal(true);
    let live_open = signal(false);
    let live_session = crate::live::session(
        Arc::clone(&session),
        status,
        live_ready,
        live_open,
        studio.meters,
    );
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
        help: signal(None),
        tour: tour::Tour::new(),
        shortcuts: shortcuts::Bindings::new(),
        recent: commands::recent_files(),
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
        analysis_open: signal(false),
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
    shell.install_menu();
    let tour = shell.tour;
    tour.watch(studio.state, tab);
    let files = shell.clone();
    let choose: Rc<dyn Fn(bool)> = Rc::new(move |create| files.pick(create));
    let live_view = live_session.clone();
    let welcome = shell.clone();
    let setup = diagnostics.clone();
    let restart = shell.clone();
    let view_studio = studio.clone();
    let live_status = studio.clone();
    let started = studio.state;
    let recovering = live_session.clone();
    let no_doc =
        move || !started.with(Option::is_some) && !live_open.get() && !recovering.recovering();
    let show_welcome = no_doc.clone();
    let show_setup = no_doc;
    let workspace_shell = shell.clone();
    let title_shell = shell.clone();
    let analysis = crate::analysis::window(
        session.clone(),
        analysis_busy,
        shell.analysis_open,
        editor.clone(),
    );
    let project = Rc::downgrade(&shell);
    let monitor =
        performance::Monitor::start(move || project.upgrade().and_then(|s| s.current_path()));
    let help_open = shell.help;
    let help = help::overlay(shell.help, session.clone());
    let settings = settings::panel(shell.clone(), session, appearance, diagnostics);
    let dialog = shell.clone();
    let modal = shell.pending;
    let switching = shell.switching;
    let active = move || tab.get() == studio::Tab::Arrange;
    let surface = view()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .child(when(
            move || active() && show_welcome() && onboarded.get(),
            move || welcome::projects(welcome.clone()),
        ))
        .child(when(
            move || active() && show_setup() && !onboarded.get(),
            move || {
                welcome::setup(
                    appearance,
                    onboarded,
                    setup.clone(),
                    status,
                    restart.clone(),
                )
            },
        ))
        .child(when(
            move || active() && !live.get() && started.with(Option::is_some),
            move || {
                view()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .child(chrome::topbar(workspace_shell.clone(), clock, transport))
                    .child(studio::panel(view_studio.clone()))
                    .child(chrome::status_line(
                        view_studio.clone(),
                        status,
                        status_runtime,
                        monitor,
                        tab,
                    ))
            },
        ))
        .child(when(
            move || active() && live.get() && (live_open.get() || live_session.recovering()),
            move || {
                view()
                    .flex_1()
                    .min_h(px(0.))
                    .child(crate::live::panel(live_view.clone(), choose.clone()))
                    .child(chrome::status_line(
                        live_status.clone(),
                        status,
                        status_runtime,
                        monitor,
                        tab,
                    ))
            },
        ))
        .child(settings)
        .child(when(
            move || tab.get() == studio::Tab::ProjectSettings,
            move || project_settings::panel(shell.clone()),
        ));
    let p = heron_native_ui::palette;
    view()
        .style_with(move |s| {
            let b = window();
            s.w(b.width).h(b.height)
        })
        .overflow_hidden()
        .bg(move || rgb(p().canvas))
        .font_family("Inter")
        .text_color(move || rgb(p().text))
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .disabled(move || {
                    switching.get()
                        || modal.get().is_some()
                        || tour.active()
                        || help_open.get().is_some()
                })
                .child(
                    view()
                        .h(px(38.))
                        .border_b_1()
                        .border_color(|| rgb(heron_native_ui::palette().border))
                        .style_with(|s| {
                            let insets = desktop::title_bar();
                            s.pl(px(insets.left.0.max(9.))).pr(px(insets.right.0))
                        })
                        .flex_shrink_0()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .bg(move || rgb(p().surface))
                        .child(heron_native_ui::brand::logo(15.))
                        .child(
                            text("Heron")
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(|| rgb(heron_native_ui::palette().action)),
                        )
                        .child(when(
                            move || {
                                onboarded.get() || started.with(Option::is_some) || live_open.get()
                            },
                            || menu_bar().title_class("px-2 text-xs"),
                        ))
                        .child(
                            view()
                                .flex_1()
                                .h_full()
                                .justify_center()
                                .items_center()
                                .window_drag(true)
                                .child(
                                    text(move || {
                                        if title_shell.live.get() {
                                            return title_shell
                                                .live_session
                                                .current_path()
                                                .and_then(|p| {
                                                    p.file_stem()
                                                        .map(|s| s.to_string_lossy().into_owned())
                                                })
                                                .unwrap_or_else(|| {
                                                    crate::i18n::message("No project open")
                                                });
                                        }
                                        title_shell.studio.state.with(|s| {
                                            s.as_ref()
                                                .map(|s| {
                                                    format!(
                                                        "{}{}",
                                                        s.configuration.name,
                                                        if s.dirty { " •" } else { "" }
                                                    )
                                                })
                                                .unwrap_or_else(|| {
                                                    crate::i18n::message("No project open")
                                                })
                                        })
                                    })
                                    .text_size(px(10.))
                                    .text_color(|| rgb(heron_native_ui::palette().muted)),
                                ),
                        )
                        .child(chrome::window_controls()),
                )
                .child(recovery)
                .child(editor::editor_window(editor))
                .child(analysis)
                .child(studio.recovery_prompt())
                .child(surface)
                .child(
                    text(move || status.get())
                        .text_size(px(12.))
                        .text_color(move || rgb(p().warning))
                        .style_with(move |s| {
                            if status.get().is_empty()
                                || (active() && (live_open.get() || started.with(Option::is_some)))
                            {
                                s.hidden()
                            } else {
                                s.px(px(14.)).py(px(4.))
                            }
                        }),
                ),
        )
        .child(tour.overlay())
        .child(help)
        .child(dynamic(move || {
            let goal = dialog.pending.get()?;
            let save = dialog.clone();
            let preserve = dialog.clone();
            let discard = dialog.clone();
            let cancel = dialog.clone();
            let a = goal.clone();
            let b = goal.clone();
            Some(
                view()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .w_full()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x000000aa))
                    .child(
                        view()
                            .w(|| px(440f32.min(window().width.0)))
                            .p(px(22.))
                            .gap(px(16.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(move || rgb(p().strong))
                            .bg(move || rgb(p().surface))
                            .child(heron_native_ui::heading(|| {
                                crate::i18n::message("The project has unsaved edits")
                            }))
                            .child(text(move || status.get()).text_size(px(12.)))
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(action("Save and continue", move || {
                                        save.leave(a.clone(), CloseChoice::Save)
                                    }))
                                    .child(action("Discard edits", move || {
                                        discard.leave(b.clone(), CloseChoice::Discard)
                                    }))
                                    .child(action("Keep for recovery", move || {
                                        preserve.leave(goal.clone(), CloseChoice::Recover)
                                    }))
                                    .child(action("Cancel", move || cancel.pending.set(None))),
                            ),
                    ),
            )
        }))
}
