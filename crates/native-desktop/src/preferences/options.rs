use heron_audio_host::runtime::embedded::EmbeddedRuntimeConfig;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub workers: Option<usize>,
    pub blocking_threads: Option<usize>,
    pub swap: Option<PathBuf>,
    pub recording_precision: Option<heron_project_document::takes::RecordingPrecision>,
    pub latency_budget_ms: Option<u32>,
    pub software_monitoring: Option<bool>,
}

fn path() -> io::Result<PathBuf> {
    let release = std::env::current_exe()?
        .parent()
        .is_some_and(crate::diagnostics::release_authority);
    crate::diagnostics::profile(release)
        .map(|p| p.join("studio-settings.json"))
        .ok_or_else(|| io::Error::other("Missing settings directory"))
}

impl Options {
    pub fn read() -> io::Result<Self> {
        match fs::File::open(path()?) {
            Ok(f) => Ok(serde_json::from_reader(f)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self) -> io::Result<()> {
        let path = path()?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(&path)?;
        Ok(())
    }
    pub fn recording_precision(&self) -> heron_project_document::takes::RecordingPrecision {
        self.recording_precision
            .or(super::get().recording_precision)
            .unwrap_or_default()
    }
    pub fn runtime(&self) -> EmbeddedRuntimeConfig {
        let previous = super::get().runtime();
        EmbeddedRuntimeConfig {
            worker_threads: self.workers.unwrap_or(previous.worker_threads).clamp(1, 8),
            max_blocking_threads: self
                .blocking_threads
                .unwrap_or(previous.max_blocking_threads)
                .clamp(2, 16),
        }
    }
}

pub(crate) fn recovery_root(default: PathBuf) -> PathBuf {
    Options::read()
        .ok()
        .and_then(|v| v.swap)
        .map(|p| p.join("heron-native"))
        .unwrap_or_else(|| super::get().recovery_root(default))
}
