//! Composition boundary for the bundled NSH view. Documents, file handles,
//! plug-in editors and the audio clock never travel through QuickJS.
use super::*;
use crate::i18n::message;
use nsh_core::element::Scope;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) struct Launch {
    pub audio: Arc<AudioSession>,
    pub diagnostics: Arc<crate::diagnostics::Diagnostics>,
    pub initial: Option<PathBuf>,
    pub live: bool,
    pub handoff: crate::updates::Handoff,
}

pub(super) fn bundle() -> platform::Bundle {
    platform::Bundle::source(include_str!(concat!(env!("OUT_DIR"), "/heron.js")).to_owned())
        .with_app_id(Some(APPLICATION_ID))
}

fn components() -> Registry {
    let mut registry = Registry::ui_set("heron");
    registry
        .register::<HeronFrame>()
        .register::<HeronAlert>()
        .register::<HeronDialogAction>()
        .register::<HeronSession>()
        .register::<HeronPane>()
        .register::<StudioPane>();
    registry
}

pub(super) fn registries(launch: Launch) -> Vec<Registry> {
    let mut registry = components();
    registry.setup(move || global::<Option<Launch>>().set(Some(launch.clone())));
    vec![
        nsh_base::registry_of([nsh_base::parts::core as nsh_base::parts::Part]),
        registry,
    ]
}

struct Workspace {
    shell: Rc<Shell>,
    session: Arc<AudioSession>,
    diagnostics: Arc<crate::diagnostics::Diagnostics>,
    appearance: Signal<String>,
    onboarded: Signal<bool>,
    clock: Signal<String>,
    transport: Signal<u32>,
    runtime: Signal<Option<heron_dsp_runtime::protocol::AudioRuntime>>,
    monitor: performance::Monitor,
}

// Scoped to the UI engine. A pane cannot attach to a replacement session
// using a stale handle. The session component owns the strong reference.
#[derive(Default)]
struct Mounted {
    id: u32,
    workspace: std::rc::Weak<Workspace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum Page {
    Setup,
    Welcome,
    Studio,
    Live,
    Settings,
    ProjectSettings,
    Empty,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ScreenState {
    pub workspace: u32,
    pub page: Page,
    pub inspector: bool,
    pub dock: Option<studio::Dock>,
    pub sidebar: Option<studio::RightPanel>,
    pub menu: bool,
    pub blocked: bool,
    pub confirming: bool,
    pub switching: bool,
    pub title: String,
    pub status: String,
}

impl Workspace {
    fn screen(&self, workspace: u32) -> ScreenState {
        let shell = &self.shell;
        let studio = shell.studio.state.with(|s| {
            s.as_ref().map(|s| {
                format!(
                    "{}{}",
                    s.configuration.name,
                    if s.dirty { " •" } else { "" }
                )
            })
        });
        let live = shell.live.get();
        let open = shell.live_open.get();
        let ready = self.onboarded.get();
        let page = match shell.tab.get() {
            studio::Tab::Settings => Page::Settings,
            studio::Tab::ProjectSettings => Page::ProjectSettings,
            studio::Tab::Arrange if live && (open || shell.live_session.recovering()) => Page::Live,
            studio::Tab::Arrange if !live && studio.is_some() => Page::Studio,
            studio::Tab::Arrange
                if studio.is_none() && !open && !shell.live_session.recovering() =>
            {
                if ready {
                    Page::Welcome
                } else {
                    Page::Setup
                }
            }
            studio::Tab::Arrange => Page::Empty,
        };
        let menu = ready || open || studio.is_some();
        let title = if live {
            shell
                .live_session
                .current_path()
                .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        } else {
            studio
        };
        let confirming = shell.pending.get().is_some();
        let switching = shell.switching.get();
        ScreenState {
            workspace,
            page,
            inspector: shell.studio.panels.inspector.get(),
            dock: shell.studio.panels.dock.get(),
            sidebar: shell.studio.panels.right.get(),
            menu,
            confirming,
            switching,
            title: title.unwrap_or_else(|| message("No project open")),
            status: shell.status.get(),
            blocked: switching || confirming || shell.tour.active() || shell.help.get().is_some(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Colors {
    pub text: String,
    pub muted: String,
    pub surface: String,
    pub raised: String,
    pub border: String,
    pub emphasis_hover: String,
    pub emphasis_text: String,
    pub action: String,
    pub accent: String,
    pub highlight: String,
    pub warning: String,
}

fn colors() -> Colors {
    let p = heron_native_ui::palette();
    let hex = |c: u32| format!("#{c:06x}");
    Colors {
        text: hex(p.text),
        muted: hex(p.muted),
        surface: hex(p.surface),
        raised: hex(p.raised),
        border: hex(p.border),
        emphasis_hover: hex(p.emphasis_hover),
        emphasis_text: hex(p.emphasis_text),
        action: hex(p.action),
        accent: hex(p.accent),
        highlight: hex(p.action_hover),
        warning: hex(p.warning),
    }
}

#[derive(Debug, Clone, PartialEq, Event)]
pub enum SessionEvent {
    #[args(value)]
    Navigate(ScreenState),
    #[args(value)]
    Appearance(Colors),
    #[args(value)]
    Labels(Vec<String>),
}

#[derive(Clone, PartialEq, Props)]
pub struct SessionProps {
    pub labels: Vec<String>,
}

pub struct WorkspaceApi {
    workspace: Rc<Workspace>,
}

impl WorkspaceApi {
    fn resolve(&self, choice: CloseChoice) {
        let shell = &self.workspace.shell;
        if let Some(goal) = shell.pending.get_untracked() {
            shell.leave(goal, choice);
        }
    }
}

#[methods]
impl WorkspaceApi {
    pub fn new_studio(&self) {
        self.workspace.shell.pick_kind(true, false);
    }
    pub fn new_live(&self) {
        self.workspace.shell.pick_kind(true, true);
    }
    pub fn open_project(&self) {
        self.workspace.shell.pick(false);
    }
    pub fn save(&self) {
        self.resolve(CloseChoice::Save);
    }
    pub fn discard(&self) {
        self.resolve(CloseChoice::Discard);
    }
    pub fn request_quit(&self) {
        self.workspace.shell.request(Destination::Quit);
    }
    pub fn cancel(&self) {
        let shell = &self.workspace.shell;
        if !shell.switching.get_untracked() {
            shell.pending.set(None);
        }
    }
}

#[component(methods = WorkspaceApi)]
pub fn HeronSession(props: SessionProps, cx: Scope<SessionEvent>) -> impl IntoElement {
    let Some(Launch {
        audio: session,
        live: initial_live,
        initial,
        handoff,
        diagnostics,
    }) = global::<Option<Launch>>().get_untracked()
    else {
        return text("Unable to initialize Heron").into_element();
    };
    let status = signal(String::new());
    crate::i18n::restore();
    crate::plugin_picker::prepare();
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
        editor.clone(),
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
    studio.panels.restore();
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
    let project = Rc::downgrade(&shell);
    let monitor =
        performance::Monitor::start(move || project.upgrade().and_then(|s| s.current_path()));
    let workspace = Rc::new(Workspace {
        shell: shell.clone(),
        session: session.clone(),
        diagnostics,
        appearance,
        onboarded,
        clock,
        transport,
        runtime: status_runtime,
        monitor,
    });
    let slot = global::<Mounted>();
    let id = slot.with_untracked(|previous| previous.id.wrapping_add(1));
    slot.set(Mounted {
        id,
        workspace: Rc::downgrade(&workspace),
    });
    cx.methods(WorkspaceApi {
        workspace: workspace.clone(),
    });
    effect(move || {
        cx.emit(SessionEvent::Labels(
            props.labels.iter().map(|s| message(s)).collect(),
        ))
    });
    effect(move || cx.emit(SessionEvent::Appearance(colors())));
    // Only publish visible screen changes, never a snapshot per edit or meter tick.
    let screen = computed(move || workspace.screen(id));
    effect(move || cx.emit(SessionEvent::Navigate(screen.get())));
    view()
        .flex_shrink_0()
        .child(crate::device_recovery::panel(
            session.clone(),
            studio.clone(),
            live,
            live_session,
            recovering_device,
            status,
        ))
        .child(editor::editor_window(
            editor.clone(),
            Rc::downgrade(&studio),
        ))
        .child(crate::analysis::window(
            session,
            analysis_busy,
            shell.analysis_open,
            editor,
        ))
        .child(studio.recovery_prompt())
        .into_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum, Default)]
pub enum PaneKind {
    #[default]
    Logo,
    WelcomeLogo,
    Menu,
    WindowControls,
    Atmosphere,
    Recent,
    Setup,
    Transport,
    Live,
    Status,
    Settings,
    ProjectSettings,
    Tour,
    Help,
}

#[derive(Clone, PartialEq, Props)]
pub struct PaneProps {
    pub workspace: u32,
    pub kind: PaneKind,
}

#[component]
pub fn HeronPane(props: PaneProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let Some(w) = mounted(props.workspace) else {
        return view().into_element();
    };
    let shell = w.shell.clone();
    match props.kind {
        PaneKind::Logo => heron_native_ui::brand::logo(15.).into_element(),
        PaneKind::WelcomeLogo => heron_native_ui::brand::logo(22.).into_element(),
        PaneKind::Menu => heron_native_ui::menu::application_bar().into_element(),
        PaneKind::WindowControls => chrome::window_controls().into_element(),
        PaneKind::Atmosphere => welcome::atmosphere(true).into_element(),
        PaneKind::Recent => welcome::recent(shell).into_element(),
        PaneKind::Setup => welcome::setup(
            w.appearance,
            w.onboarded,
            w.diagnostics.clone(),
            shell.status,
            shell,
        )
        .into_element(),
        PaneKind::Transport => chrome::topbar(shell, w.clock, w.transport).into_element(),
        PaneKind::Live => crate::live::panel(
            shell.live_session.clone(),
            Rc::new(move |create| shell.pick(create)),
        )
        .into_element(),
        PaneKind::Status => chrome::status_line(
            shell.studio.clone(),
            shell.status,
            w.runtime,
            w.monitor,
            shell.tab,
        )
        .into_element(),
        PaneKind::Settings => settings::panel(
            shell,
            w.session.clone(),
            w.appearance,
            w.diagnostics.clone(),
            w.runtime,
        )
        .into_element(),
        PaneKind::ProjectSettings => project_settings::panel(shell).into_element(),
        PaneKind::Tour => shell.tour.overlay().into_element(),
        PaneKind::Help => help::overlay(shell.help, w.session.clone()).into_element(),
    }
}

#[derive(Clone, PartialEq, Props)]
pub struct FrameProps {
    #[prop(default)]
    pub children: Prop<Children>,
}

// NSH ViewStyle only accepts box styles. Provide the inherited font and
// foreground once so native tools and TSX labels use the same typography.
#[component]
pub fn HeronFrame(props: FrameProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    view()
        .style_with(|s| {
            let b = window();
            s.w(b.width).h(b.height)
        })
        .overflow_hidden()
        .font_family("Inter")
        .bg(|| rgb(heron_native_ui::palette().canvas))
        .text_color(|| rgb(heron_native_ui::palette().text))
        .child(props.children)
}

#[derive(Clone, PartialEq, Props)]
pub struct AlertProps {
    pub title: String,
    pub eyebrow: String,
    pub description: String,
    pub detail: String,
    pub busy: Prop<bool>,
    #[prop(default)]
    pub children: Prop<Children>,
}

#[derive(Debug, Clone, PartialEq, Event)]
pub enum DialogEvent {
    Cancel,
}

#[component]
pub fn HeronAlert(props: AlertProps, cx: Scope<DialogEvent>) -> impl IntoElement {
    let busy = props.busy;
    super::dialog::alert(
        super::dialog::Warning {
            eyebrow: props.eyebrow,
            title: props.title,
            description: props.description,
            detail: props.detail,
        },
        move || busy.get(),
        move || cx.emit(DialogEvent::Cancel),
        props.children,
    )
}

#[derive(Clone, PartialEq, Props)]
pub struct DialogActionProps {
    pub label: String,
    pub tone: super::dialog::DialogTone,
}

#[derive(Debug, Clone, PartialEq, Event)]
pub enum DialogActionEvent {
    Press,
}

#[component]
pub fn HeronDialogAction(
    props: DialogActionProps,
    cx: Scope<DialogActionEvent>,
) -> impl IntoElement {
    super::dialog::alert_action(props.label, props.tone, move || {
        cx.emit(DialogActionEvent::Press)
    })
}

fn mounted(id: u32) -> Option<Rc<Workspace>> {
    global::<Mounted>().with_untracked(|slot| slot.workspace.upgrade().filter(|_| slot.id == id))
}

#[derive(Clone, PartialEq, Props)]
pub struct StudioProps {
    pub workspace: u32,
    pub part: studio::StudioPart,
    #[prop(default)]
    pub children: Prop<Children>,
}

#[component]
pub fn StudioPane(props: StudioProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let Some(w) = mounted(props.workspace) else {
        return view().into_element();
    };
    studio::workspace_part(w.shell.studio.clone(), props.part, props.children).into_element()
}
