use heron_dsp_runtime::protocol::{PluginFormat, PluginLocator};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub builtin_id: String,
    pub name: String,
    kind: String,
    format: String,
    pub native_id: String,
    bundle_name: String,
}
impl Entry {
    pub fn instrument(&self) -> bool {
        self.kind == "instrument"
    }
    pub fn portable_locator(&self) -> PluginLocator {
        PluginLocator {
            format: PluginFormat::Vst3,
            artifact_path: self.bundle_name.clone(),
            native_id: self.native_id.clone(),
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema_version: u32,
    version: String,
    source_commit: String,
    platform: String,
    plugins: Vec<Entry>,
}

fn directory() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bin = exe.parent().ok_or("Missing executable directory")?;
    #[cfg(windows)]
    let dir = bin.join("plugins");
    #[cfg(target_os = "macos")]
    let dir = bin.join("../Resources/plugins");
    #[cfg(target_os = "linux")]
    let dir = bin.join("../share/heron-native/plugins");
    #[cfg(debug_assertions)]
    if !dir.exists() {
        let dev = bin.join("../bundles");
        if dev.exists() {
            return Ok(dev);
        }
    }
    #[cfg(test)]
    if !dir.exists() {
        return Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/bundles"));
    }
    Ok(dir)
}
fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos-universal"
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        "windows-x64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "linux-arm64"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-x64"
    } else {
        "unsupported"
    }
}

pub fn inventory() -> Result<Vec<Entry>, String> {
    read(&directory()?)
}
fn read(dir: &Path) -> Result<Vec<Entry>, String> {
    let input = std::fs::read(dir.join("bundle-manifest.json"))
        .map_err(|e| format!("Bundled plug-ins unavailable: {e}"))?;
    let m: Manifest = serde_json::from_slice(&input).map_err(|e| e.to_string())?;
    if m.schema_version != 1
        || m.platform != platform()
        || m.plugins.is_empty()
        || m.version.split('.').count() != 3
        || !m
            .version
            .split('.')
            .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        || m.source_commit.len() != 40
        || !m
            .source_commit
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("Invalid bundled plug-in inventory".into());
    }
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut classes = BTreeSet::new();
    for e in &m.plugins {
        if e.format != "vst3"
            || !matches!(e.kind.as_str(), "effect" | "instrument")
            || e.name.trim().is_empty()
            || !e
                .builtin_id
                .strip_prefix("live.minori.heron.")
                .is_some_and(|tail| {
                    !tail.is_empty()
                        && tail.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)
                        })
                })
            || !e.bundle_name.ends_with(".vst3")
            || e.bundle_name.starts_with('.')
            || e.bundle_name.contains(['/', '\\', ':'])
            || e.native_id.len() != 32
            || !e
                .native_id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
            || !ids.insert(&e.builtin_id)
            || !names.insert(e.bundle_name.to_lowercase())
            || !classes.insert(&e.native_id)
        {
            return Err("Invalid bundled plug-in entry".into());
        }
        if let Some((class, instrument)) = known(&e.builtin_id)
            && (e.native_id != class || e.instrument() != instrument)
        {
            return Err("Bundled plug-in identity changed".into());
        }
    }
    Ok(m.plugins)
}
fn known(id: &str) -> Option<(&'static str, bool)> {
    Some(match id.strip_prefix("live.minori.heron.")? {
        "gain" => ("46774F504DF84B4AC1F308AB88DD3677", false),
        "eq" => ("8A8341D5CA36B6C9A9572788F40EBB9F", false),
        "sine" => ("C1351DFA4DDD4B4AC1F30896F6D9DF76", true),
        "metronome" => ("8CD16A11027ACC7FDF0C1419E86D1024", true),
        "revox" => ("801E1EF7D1FBA46DD7EE039C0317622C", false),
        "repitch" => ("B3C6C5BCC36E4A1173BC693A14112A03", false),
        _ => return None,
    })
}
pub fn resolve(
    id: &str,
    locator: &PluginLocator,
    instrument: bool,
) -> Result<PluginLocator, String> {
    let dir = directory()?.canonicalize().map_err(|e| e.to_string())?;
    let e = read(&dir)?
        .into_iter()
        .find(|e| {
            e.builtin_id == id
                && e.native_id == locator.native_id
                && e.instrument() == instrument
                && locator.format == PluginFormat::Vst3
        })
        .ok_or("The bundled plug-in is unavailable")?;
    let path = dir
        .join(e.bundle_name)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.starts_with(&dir) {
        return Err("Bundled plug-in resolves outside its installation".into());
    }
    Ok(PluginLocator {
        format: PluginFormat::Vst3,
        artifact_path: path.to_str().ok_or("Invalid plug-in path")?.into(),
        native_id: e.native_id,
    })
}
