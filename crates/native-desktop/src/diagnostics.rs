mod consent;
mod sdk;
#[cfg(test)]
mod tests;

use consent::{Consent, prepare};
use nsh_core::prelude::*;
use sdk::Sdk;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const DSN: &str = "https://a4d67c4fbb1ebf80e86024c24cd06a40@o4512208564453376.ingest.us.sentry.io/4512208570679296";
const NONPRODUCTION: &str = ".heron-nonproduction";

struct State {
    profile: PathBuf,
    _exclusive: File,
    consent: Consent,
    sdk: Option<Sdk>,
}

// The SDK and consent commit share a mutex outside the audio callback. Holding
// the profile lock stops overlapping processes from re-enabling a revoked epoch.
pub struct Diagnostics(Mutex<Result<State, String>>);

pub(crate) fn profile(release: bool) -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join(if release {
        "Heron Native"
    } else {
        "Heron Native Development"
    }))
}

pub(crate) fn release_authority(bin: &Path) -> bool {
    #[cfg(target_os = "macos")]
    let marker = bin.join("../Resources/heron-release");
    #[cfg(not(target_os = "macos"))]
    let marker = bin.join("heron-release");
    if cfg!(debug_assertions)
        || option_env!("HERON_RELEASE_BUILD") != Some("true")
        || fs::read_to_string(marker).ok().as_deref().map(str::trim)
            != Some(env!("CARGO_PKG_VERSION"))
    {
        return false;
    }
    if std::env::vars_os().any(|(k, _)| {
        let k = k.to_string_lossy();
        k.starts_with("HERON_TEST_")
            || k.starts_with("VITEST")
            || k.starts_with("PLAYWRIGHT_")
            || k.starts_with("PW_TEST_")
            || matches!(
                k.as_ref(),
                "CI" | "JEST_WORKER_ID"
                    | "NODE_TEST_CONTEXT"
                    | "HERON_E2E_EXECUTABLE"
                    | "ELECTRON_RUN_AS_NODE"
                    | "HERON_RENDERER_URL"
            )
    }) {
        return false;
    }
    if std::env::var_os("HERON_RELEASE_BUILD").is_some_and(|v| v != "true")
        || std::env::var_os("NODE_ENV").is_some_and(|v| v != "production")
    {
        return false;
    }
    let harness = |a: &str| {
        a.starts_with("--inspect")
            || a.starts_with("--remote-debugging")
            || a.starts_with("--test")
            || a.starts_with("--enable-automation")
    };
    !std::env::args_os()
        .skip(1)
        .any(|a| harness(&a.to_string_lossy()))
        && !std::env::var_os("NODE_OPTIONS")
            .is_some_and(|options| options.to_string_lossy().split_whitespace().any(harness))
}

impl Diagnostics {
    pub fn start() -> Arc<Self> {
        let start = || -> Result<State, String> {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let bin = exe.parent().ok_or("Missing application directory")?;
            let release = release_authority(bin);
            let profile = profile(release).ok_or("Missing settings directory")?;
            let open = || -> io::Result<File> {
                fs::create_dir_all(&profile)?;
                if !release {
                    fs::write(profile.join(NONPRODUCTION), b"development\n")?;
                }
                let file = File::options()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(profile.join("diagnostics.lock"))?;
                file.try_lock().map_err(io::Error::from)?;
                Ok(file)
            };
            let lock =
                open().map_err(|e| format!("Crash reporting preferences unavailable: {e}"))?;
            let consent = Consent::read(&profile);
            let epoch = consent.epoch().filter(|_| {
                release && matches!(profile.join(NONPRODUCTION).try_exists(), Ok(false))
            });
            let sdk = prepare(&profile, epoch).ok().and_then(|()| {
                epoch
                    .and_then(|e| Sdk::start(bin, &profile.join("crash-reports").join(e), DSN).ok())
            });
            Ok(State {
                profile,
                _exclusive: lock,
                consent,
                sdk,
            })
        };
        Arc::new(Self(Mutex::new(start())))
    }

    fn enabled(&self) -> Result<bool, String> {
        self.0
            .lock()
            .map_err(|_| "Diagnostics state unavailable".to_owned())?
            .as_ref()
            .map(|s| s.consent.epoch().is_some())
            .map_err(Clone::clone)
    }

    fn set(&self, enabled: bool) -> Result<(), String> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| "Diagnostics state unavailable".to_owned())?;
        let state = state.as_mut().map_err(|e| e.clone())?;
        state.consent = Consent::commit(&state.profile, enabled).map_err(|e| e.to_string())?;
        if !enabled {
            if let Some(sdk) = state.sdk.take() {
                sdk.revoke();
                drop(sdk);
            }
            prepare(&state.profile, None).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn preferences(self: &Arc<Self>, status: Signal<String>) -> impl IntoElement + use<> {
        let opened = signal(false);
        let reporter = Arc::clone(self);
        let tasks = crate::tasks::WindowTasks::here();
        let enabled = signal(reporter.enabled());
        let busy = signal(false);
        view().gap_2()
            .child(crate::app::action("Crash reporting", move || opened.set(!opened.get_untracked())))
            .child(when(move || opened.get(), move || {
                let state = Arc::clone(&reporter);
                view().gap_1()
                    .child(crate::i18n::caption("Crash reports include stack and process memory that can contain paths or sensitive data."))
                    .child(dynamic(move || match enabled.get() {
                        Err(err) => text(err).into_element(),
                        Ok(on) => {
                            let state = Arc::clone(&state);
                            let label = if on { "Disable crash reporting" } else { "Enable crash reporting on next launch" };
                            crate::app::action(label, move || {
                                if busy.get_untracked() { return; }
                                busy.set(true);
                                let state = Arc::clone(&state);
                                tasks.spawn(async move {
                                    let result = blocking(move || (state.set(!on), state.enabled())).await;
                                    match result {
                                        Ok((outcome, committed)) => {
                                            enabled.set(committed);
                                            if let Err(error) = outcome { status.set(error); }
                                        }
                                        Err(error) => status.set(error.to_string()),
                                    }
                                    busy.set(false);
                                });
                            }).into_element()
                        }
                    }))
            }))
    }
}
