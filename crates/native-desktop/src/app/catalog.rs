use super::settings::{form_row, small_action};
use crate::i18n::caption;
use crate::plugin_instance::{self, Choice};
use heron_native_ui::palette;
use nsh_core::{prelude::*, storage::Storage};
use std::path::{Path, PathBuf};

const CACHE: &str = "audio-plugin-catalog";
pub(crate) fn cached() -> Vec<Choice> {
    Storage::get_item(CACHE)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let common = std::env::var_os("CommonProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Common Files"));
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("Programs/Common"));
        std::iter::once(common)
            .chain(local)
            .flat_map(|p| [p.join("VST3"), p.join("CLAP")])
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        let user = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|p| p.join("Library/Audio/Plug-Ins"));
        std::iter::once(PathBuf::from("/Library/Audio/Plug-Ins"))
            .chain(user)
            .flat_map(|p| [p.join("VST3"), p.join("CLAP")])
            .collect()
    }
    #[cfg(target_os = "linux")]
    {
        let mut paths = vec![
            PathBuf::from("/usr/lib/vst3"),
            "/usr/local/lib/vst3".into(),
            "/usr/lib/clap".into(),
            "/usr/local/lib/clap".into(),
        ];
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            paths.extend([home.join(".vst3"), home.join(".clap")]);
        }
        paths
    }
}

fn find_modules(roots: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut pending = roots;
    let mut seen = std::collections::BTreeSet::new();
    let mut files = Vec::new();
    while let Some(path) = pending.pop() {
        if !path.exists() {
            continue;
        }
        let real = path.canonicalize().map_err(|e| e.to_string())?;
        if !seen.insert(real) {
            continue;
        }
        if crate::editor::format(&path).is_ok() {
            files.push(path);
            continue;
        }
        if path.is_dir() {
            for entry in path.read_dir().map_err(|e| e.to_string())? {
                pending.push(entry.map_err(|e| e.to_string())?.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

pub(crate) async fn rescan(notify: impl Fn(String)) -> Result<(Vec<Choice>, Vec<String>), String> {
    let paths = roots();
    let files = blocking(move || find_modules(paths))
        .await
        .map_err(|e| e.to_string())??;
    let mut choices = Vec::new();
    let mut errors = Vec::new();
    let count = files.len();
    for (i, path) in files.into_iter().enumerate() {
        notify(format!("{}/{}   {}", i + 1, count, path.display()));
        let location = path.clone();
        match blocking(move || probe(&path))
            .await
            .map_err(|e| e.to_string())?
        {
            Ok(list) => choices.extend(list),
            Err(e) => errors.push(format!("{} · {e}", location.display())),
        }
    }
    choices.sort_by(|a, b| a.name.cmp(&b.name));
    Storage::set_item(
        CACHE,
        &serde_json::to_string(&choices).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok((choices, errors))
}

fn metric(label: &'static str, count: impl Fn() -> Option<usize> + 'static) -> impl IntoElement {
    view()
        .gap(px(5.))
        .p(px(12.))
        .rounded(px(16.))
        .border_1()
        .border_color(|| rgb(palette().border))
        .bg(|| rgb(palette().daw_surface))
        .style_with(|s| {
            if window().width.0 > 760. {
                s.flex_1()
            } else {
                s
            }
        })
        .child(
            text(move || count().map_or_else(|| "—".into(), |n| n.to_string()))
                .text_size(px(18.))
                .font_family("Cascadia Mono")
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            caption(label)
                .text_size(px(7.))
                .text_color(|| rgb(palette().muted)),
        )
}

pub(super) fn panel(status: Signal<String>) -> impl IntoElement {
    let entries = signal(cached());
    let failures = signal(Vec::<String>::new());
    let scan = signal(false);
    let scanned = signal(false);
    let tasks = crate::tasks::WindowTasks::here();
    let progress = signal(String::new());
    let scan_plugins = move || {
        if scan.get_untracked() {
            return;
        }
        scan.set(true);
        tasks.spawn(async move {
            match rescan(move |label| progress.set(label)).await {
                Ok((choices, errors)) => {
                    entries.set(choices);
                    failures.set(errors);
                    scanned.set(true);
                }
                Err(e) => status.set(e),
            }
            progress.set(String::new());
            scan.set(false);
        });
    };
    if Storage::get_item(CACHE).is_none() {
        scan_plugins();
    }
    let summary = view()
        .gap(px(8.))
        .style_with(|s| {
            if window().width.0 > 760. {
                s.flex_row()
            } else {
                s
            }
        })
        .child(metric("Compatible effects", move || {
            Some(entries.with(|v| v.iter().filter(|p| !p.instrument).count()))
        }))
        .child(metric("Compatible instruments", move || {
            Some(entries.with(|v| v.iter().filter(|p| p.instrument).count()))
        }))
        .child(metric("Unavailable", move || {
            scanned.get().then(|| failures.with(Vec::len))
        }));
    let discovery = view()
        .gap(px(8.))
        .child(
            small_action("Rescan audio plug-ins", true, scan_plugins)
                .self_start()
                .disabled(move || scan.get()),
        )
        .child(text(move || progress.get()).text_size(px(9.)));
    view()
        .child(form_row(
            "Catalog status",
            "Discovery and compatibility",
            summary,
        ))
        .child(form_row(
            "Plug-in discovery",
            "Search VST3 and CLAP locations for installed plug-ins.",
            discovery,
        ))
        .child(dynamic(move || {
            view()
                .gap_1()
                .child(
                    entries
                        .get()
                        .into_iter()
                        .map(|v| {
                            text(format!("{}   ·   {:?}", v.name, v.locator.format))
                                .text_size(px(9.))
                        })
                        .collect::<Vec<_>>(),
                )
                .child(
                    failures
                        .get()
                        .into_iter()
                        .map(|e| {
                            text(e)
                                .text_size(px(9.))
                                .text_color(|| rgb(palette().record))
                        })
                        .collect::<Vec<_>>(),
                )
        }))
}
fn probe(path: &Path) -> Result<Vec<Choice>, String> {
    plugin_instance::from_classes(path, crate::editor::probe_layouts(path)?)
}
