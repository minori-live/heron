pub(crate) mod options;
use heron_audio_host::runtime::embedded::EmbeddedRuntimeConfig;
use heron_dsp_runtime::protocol::AudioEngineConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

static PREFERENCES: OnceLock<Preferences> = OnceLock::new();

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Preferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_control: Option<Value>,
    pub locale: Option<String>,
    pub audio: Option<AudioEngineConfig>,
    #[serde(default)]
    recording_precision: Option<heron_project_document::takes::RecordingPrecision>,
    swap_directory: Option<PathBuf>,
    worker_threads: Option<usize>,
    blocking_threads: Option<usize>,
}

impl Preferences {
    fn from_electron(source: &Value) -> Self {
        let runtime = &source["audioHostRuntime"];
        let threads = |key: &str, min, max| {
            runtime[key]
                .as_u64()
                .filter(|v| (min..=max).contains(v))
                .map(|v| v as usize)
        };
        Self {
            audio: None,
            recording_precision: serde_json::from_value(source["recordingBitDepth"].clone()).ok(),
            keyboard: source
                .get("shortcuts")
                .and_then(|s| s.get("keyboard"))
                .cloned(),
            midi_control: source.get("midiControl").cloned(),
            locale: source["locale"]
                .as_str()
                .filter(|v| matches!(*v, "en-US" | "zh-cmn-Hans-CN"))
                .map(str::to_owned),
            swap_directory: source["swapDirectory"]
                .as_str()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
            worker_threads: threads("workerThreads", 1, 8),
            blocking_threads: threads("maxBlockingThreads", 2, 16),
        }
    }
    pub fn runtime(&self) -> EmbeddedRuntimeConfig {
        let defaults = EmbeddedRuntimeConfig::auto();
        EmbeddedRuntimeConfig {
            worker_threads: self.worker_threads.unwrap_or(defaults.worker_threads),
            max_blocking_threads: self
                .blocking_threads
                .unwrap_or(defaults.max_blocking_threads),
        }
    }
    pub fn recovery_root(&self, default: PathBuf) -> PathBuf {
        self.swap_directory
            .as_ref()
            .map(|p| p.join("heron-native"))
            .unwrap_or(default)
    }
}

fn migrate(profile: &Path, legacy: &Path) -> io::Result<Preferences> {
    let file = profile.join("migrated-preferences.json");
    match File::open(&file) {
        Ok(existing) => return serde_json::from_reader(existing).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    let source = match File::open(legacy.join("settings.json")) {
        Ok(source) => serde_json::from_reader(source)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Null,
        Err(e) => return Err(e),
    };
    let mut imported = Preferences::from_electron(&source);
    if let Ok(device) = File::open(legacy.join("native-audio-preferences.json")) {
        let p: Value = serde_json::from_reader(device)?;
        imported.audio = (|| {
            let backend = p["backend"].as_str()?;
            if !matches!(backend, "wasapi" | "asio" | "coreaudio" | "alsa" | "mock") {
                return None;
            }
            Some(AudioEngineConfig {
                backend: backend.into(),
                input_device_id: p["inputDeviceId"].as_str()?.into(),
                output_device_id: p["outputDeviceId"].as_str()?.into(),
                buffer_size: p["bufferSize"]
                    .as_u64()
                    .filter(|v| (16..=16384).contains(v))? as u32,
                session_sample_rate: None,
            })
        })();
    }
    if source.is_null() && imported.audio.is_none() {
        return Ok(imported);
    }
    fs::create_dir_all(profile)?;
    let tmp = tempfile::NamedTempFile::new_in(profile)?;
    serde_json::to_writer(tmp.as_file(), &imported)?;
    tmp.as_file().sync_all()?;
    match tmp.persist_noclobber(&file) {
        Ok(_) => Ok(imported),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            serde_json::from_reader(File::open(file)?).map_err(io::Error::other)
        }
        Err(e) => Err(e.error),
    }
}

pub(crate) fn get() -> &'static Preferences {
    PREFERENCES.get_or_init(|| {
        if option_env!("HERON_NATIVE_UPDATE_VERSION").is_none()
            || !std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(crate::diagnostics::release_authority))
                .unwrap_or(false)
        {
            return Preferences::default();
        }
        let Some(profile) = crate::diagnostics::profile(true) else {
            return Preferences::default();
        };
        let Some(parent) = profile.parent() else {
            return Preferences::default();
        };
        migrate(&profile, &parent.join("Heron")).unwrap_or_else(|error| {
            eprintln!("Could not migrate Heron preferences: {error}");
            Preferences::default()
        })
    })
}

#[test]
fn existing_install_migrates_once_and_preserves_the_source_and_consent_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("Heron");
    let native = dir.path().join("Heron Native");
    let swap = dir.path().join("recording-disk");
    fs::create_dir(&legacy).unwrap();
    let settings = legacy.join("settings.json");
    let bytes = serde_json::to_vec(&serde_json::json!({
        "locale": "zh-cmn-Hans-CN", "diagnosticsEnabled": true, "swapDirectory": swap,
        "audioHostRuntime": { "workerThreads": 3, "maxBlockingThreads": "auto" }
    }))
    .unwrap();
    fs::write(&settings, &bytes).unwrap();
    fs::write(legacy.join("native-audio-preferences.json"), br#"{"backend":"asio","inputDeviceId":"interface","outputDeviceId":"interface","bufferSize":128}"#).unwrap();
    let saved = migrate(&native, &legacy).unwrap();
    assert_eq!(saved.locale.as_deref(), Some("zh-cmn-Hans-CN"));
    assert_eq!(saved.runtime().worker_threads, 3);
    assert_eq!(saved.audio.as_ref().unwrap().buffer_size, 128);
    assert_eq!(saved.blocking_threads, None);
    assert_eq!(
        saved.recovery_root(native.clone()),
        swap.join("heron-native")
    );
    assert_eq!(fs::read(&settings).unwrap(), bytes);
    let snapshot = fs::read_to_string(native.join("migrated-preferences.json")).unwrap();
    assert!(!snapshot.contains("diagnostics"));
    fs::write(settings, b"{}").unwrap();
    assert_eq!(migrate(&native, &legacy).unwrap(), saved);
}
