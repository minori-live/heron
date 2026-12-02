use crate::{app::action, i18n::message, tasks::WindowTasks};
use heron_native_updater::{self as feed, Failure, FromHost, Offer, Ready, Transfer, Version};
use nsh_core::prelude::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq)]
enum Phase {
    Idle,
    Checking,
    Current,
    Available(Offer),
    Downloading(u64),
    Ready(Ready),
    Failed(Failure),
}
#[derive(Clone, Default)]
pub(crate) struct Handoff(Arc<Mutex<Option<Ready>>>);
impl Handoff {
    pub(crate) fn armed(&self) -> bool {
        self.0.lock().is_ok_and(|r| r.is_some())
    }
    pub(crate) fn finish(&self, shutdown: Result<(), String>) -> Result<(), String> {
        let ready = self
            .0
            .lock()
            .map_err(|_| "Update handoff unavailable")?
            .take();
        if let Some(ready) = ready {
            let result = match shutdown {
                Ok(()) => feed::handoff(&ready, FromHost::Native),
                Err(error) => {
                    eprintln!("Audio shutdown failed: {error}");
                    Err(Failure::Shutdown)
                }
            };
            if let Err(error) = result {
                if let Some(dir) = ready.path.parent() {
                    let kind = if error == Failure::Shutdown {
                        "shutdown"
                    } else {
                        "install"
                    };
                    let _ = std::fs::write(dir.join("last-failure"), kind);
                }
                return Err(format!("{}: {}", error.message(), ready.path.display()));
            }
        }
        Ok(())
    }
}
pub(crate) struct Updates {
    current: Version,
    folder: PathBuf,
    phase: Signal<Phase>,
    tasks: WindowTasks,
    transfer: RefCell<Option<Arc<Transfer>>>,
    downloaded: Signal<u64>,
    handoff: Handoff,
    quiet_since: Cell<Instant>,
    next_check: Cell<Instant>,
}
impl Drop for Updates {
    fn drop(&mut self) {
        if let Some(transfer) = self.transfer.get_mut() {
            transfer.cancel.store(true, Ordering::Relaxed);
        }
    }
}
impl Updates {
    pub(crate) fn eligible(handoff: Handoff) -> Option<Rc<Self>> {
        let current = Version::parse(option_env!("HERON_NATIVE_UPDATE_VERSION")?).ok()?;
        feed::channel(&current).ok()?;
        feed::platform()?;
        if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_none() {
            return None;
        }
        let folder = data_dir()?.join("native-updates");
        let phase = match std::fs::read_to_string(folder.join("last-failure")).as_deref() {
            Ok("install") => Phase::Failed(Failure::Install),
            Ok("shutdown") => Phase::Failed(Failure::Shutdown),
            _ => Phase::Idle,
        };
        Some(Rc::new(Self {
            current,
            folder,
            phase: signal(phase),
            tasks: WindowTasks::here(),
            transfer: RefCell::default(),
            downloaded: signal(0),
            handoff,
            quiet_since: Cell::new(Instant::now()),
            next_check: Cell::new(Instant::now()),
        }))
    }
    fn check(self: &Rc<Self>) {
        if !matches!(
            self.phase.get_untracked(),
            Phase::Idle | Phase::Current | Phase::Failed(_) | Phase::Available(_)
        ) {
            return;
        }
        let s = self.clone();
        let version = self.current.clone();
        let _ = std::fs::remove_file(self.folder.join("last-failure"));
        self.phase.set(Phase::Checking);
        self.next_check
            .set(Instant::now() + Duration::from_secs(4 * 60 * 60));
        self.tasks.spawn(async move {
            let checked = blocking(move || feed::check(&version, FromHost::Native))
                .await
                .unwrap_or(Err(Failure::Network));
            s.phase.set(match checked {
                Ok(Some(v)) => Phase::Available(v),
                Ok(None) => Phase::Current,
                Err(e) => Phase::Failed(e),
            });
        });
    }
    fn download(self: &Rc<Self>) {
        let Phase::Available(offer) = self.phase.get_untracked() else {
            return;
        };
        let transfer = Arc::new(Transfer::default());
        self.transfer.replace(Some(transfer.clone()));
        self.downloaded.set(0);
        let s = self.clone();
        let dir = self.folder.clone();
        self.phase.set(Phase::Downloading(offer.asset.size));
        self.tasks.spawn(async move {
            let result = blocking(move || feed::download(offer, &dir, &transfer))
                .await
                .unwrap_or(Err(Failure::Disk));
            s.transfer.take();
            s.phase.set(match result {
                Ok(ready) => Phase::Ready(ready),
                Err(e) => Phase::Failed(e),
            });
        });
    }
    pub(crate) fn arm(&self) -> Result<(), String> {
        let Phase::Ready(ready) = self.phase.get_untracked() else {
            return Err(message("The update is not ready"));
        };
        let mut pending = self
            .handoff
            .0
            .lock()
            .map_err(|_| message("The update is not ready"))?;
        *pending = Some(ready);
        Ok(())
    }
    pub(crate) fn panel<I: Fn() -> bool + 'static, F: Fn() + 'static>(
        self: &Rc<Self>,
        idle: I,
        install: F,
    ) -> impl IntoElement + use<I, F> {
        let idle = Rc::new(idle);
        let s = self.clone();
        let activity = idle.clone();
        self.tasks.spawn(async move {
            loop {
                timer(Duration::from_secs(1)).await;
                if let Some(transfer) = s.transfer.borrow().as_ref() {
                    s.downloaded.set(transfer.bytes.load(Ordering::Relaxed));
                }
                if !activity() {
                    s.quiet_since.set(Instant::now());
                    continue;
                }
                if s.quiet_since.get().elapsed() < Duration::from_secs(30) {
                    continue;
                }
                if matches!(s.phase.get_untracked(), Phase::Available(_)) {
                    s.download()
                } else if Instant::now() >= s.next_check.get()
                    && matches!(
                        s.phase.get_untracked(),
                        Phase::Idle | Phase::Current | Phase::Failed(_)
                    )
                {
                    s.check()
                }
            }
        });
        let s = self.clone();
        let install = Rc::new(install);
        dynamic(move || {
            let mut row = view().flex_row().gap_2().items_center();
            match s.phase.get() {
                Phase::Idle | Phase::Current | Phase::Failed(_) => {
                    let check = s.clone();
                    row = row.child(action("Check for updates", move || check.check()));
                    if let Phase::Failed(e) = s.phase.get() {
                        row = row.child(text(message(e.message())))
                    }
                    if matches!(s.phase.get(), Phase::Current) {
                        row = row.child(text(message("Heron is up to date")))
                    }
                }
                Phase::Checking => row = row.child(text(message("Checking for updates"))),
                Phase::Available(offer) => {
                    let get = s.clone();
                    let idle = idle.clone();
                    row = row
                        .child(text(offer.version.to_string()))
                        .child(action("Download update", move || {
                            if idle() && get.quiet_since.get().elapsed() >= Duration::from_secs(30)
                            {
                                get.download()
                            }
                        }))
                        .child(text(message("Download is available while audio is idle")));
                }
                Phase::Downloading(total) => {
                    let cancel = s.clone();
                    let percent = s.downloaded.get() * 100 / total;
                    row = row
                        .child(text(crate::i18n::formatted(
                            "Downloaded {percent}%",
                            &[("percent", percent.to_string())],
                        )))
                        .child(action("Cancel download", move || {
                            if let Some(transfer) = cancel.transfer.borrow().as_ref() {
                                transfer.cancel.store(true, Ordering::Relaxed)
                            }
                        }));
                }
                Phase::Ready(ready) => {
                    let install = install.clone();
                    row = row
                        .child(text(ready.offer.version.to_string()))
                        .child(action("Restart and update", move || install()));
                }
            }
            row
        })
    }
}
