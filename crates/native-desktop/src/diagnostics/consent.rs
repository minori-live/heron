use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::Path,
};

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Consent {
    pub diagnostics_enabled: bool,
    #[serde(default)]
    pub diagnostics_consent_epoch: Option<String>,
}

impl Consent {
    pub fn read(profile: &Path) -> Self {
        File::open(profile.join("diagnostics.json"))
            .ok()
            .and_then(|f| serde_json::from_reader(f).ok())
            .unwrap_or_default()
    }

    pub fn epoch(&self) -> Option<&str> {
        if !self.diagnostics_enabled {
            return None;
        }
        let epoch = self
            .diagnostics_consent_epoch
            .as_deref()
            .unwrap_or("legacy");
        if epoch == "legacy" || uuid::Uuid::try_parse(epoch).is_ok_and(|id| id.to_string() == epoch)
        {
            Some(epoch)
        } else {
            None
        }
    }

    pub fn commit(profile: &Path, enable: bool) -> io::Result<Self> {
        let consent = Self {
            diagnostics_enabled: enable,
            diagnostics_consent_epoch: Some(uuid::Uuid::new_v4().to_string()),
        };
        let mut temp = tempfile::NamedTempFile::new_in(profile)?;
        serde_json::to_writer(&mut temp, &consent)?;
        temp.as_file().sync_all()?;
        temp.persist(profile.join("diagnostics.json"))?;
        #[cfg(unix)]
        File::open(profile)?.sync_all()?;
        Ok(consent)
    }
}

/// Remove only Heron's private crash cache. An unexpected link is a failure to
/// establish a clean epoch, so the SDK must stay off for this launch.
pub(super) fn prepare(profile: &Path, keep: Option<&str>) -> io::Result<()> {
    let root = profile.join("crash-reports");
    match fs::symlink_metadata(&root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
        Ok(m) if !m.is_dir() || m.is_symlink() => {
            return Err(io::Error::other("Unexpected crash cache path"));
        }
        Ok(_) => {
            for entry in fs::read_dir(&root)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_symlink() {
                    return Err(io::Error::other("Unexpected link in crash cache"));
                }
                if Some(entry.file_name().to_str().unwrap_or("")) != keep {
                    if kind.is_dir() {
                        fs::remove_dir_all(entry.path())?;
                    } else {
                        fs::remove_file(entry.path())?;
                    }
                }
            }
        }
    }
    if let Some(epoch) = keep {
        fs::create_dir_all(root.join(epoch))?;
    }
    Ok(())
}
