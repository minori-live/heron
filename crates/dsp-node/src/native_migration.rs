//! The transition Electron main process uses the shipping native update format
//! and verifier. The renderer never receives a file path or chooses an executable.
use heron_native_updater::{self as feed, Failure, FromHost, Offer, Ready, Transfer, Version};
use napi::{Error, Result};
use napi_derive::napi;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

fn invalid(error: Failure) -> Error {
    Error::from_reason(error.message())
}

#[napi]
pub struct NativeMigration {
    current: Version,
    directory: PathBuf,
    offer: Arc<Mutex<Option<Offer>>>,
    size: AtomicU64,
    transfer: Arc<Transfer>,
}

#[napi]
impl NativeMigration {
    #[napi(constructor)]
    pub fn new(version: String, directory: String) -> Result<Self> {
        if version != env!("CARGO_PKG_VERSION") || feed::platform().is_none() {
            return Err(invalid(Failure::Metadata));
        }
        let current = Version::parse(&version).map_err(|_| invalid(Failure::Metadata))?;
        Ok(Self {
            current,
            directory: PathBuf::from(directory),
            offer: Default::default(),
            size: AtomicU64::new(0),
            transfer: Default::default(),
        })
    }

    #[napi]
    pub async fn check(&self) -> Result<Option<String>> {
        let current = self.current.clone();
        let next = tokio::task::spawn_blocking(move || feed::check(&current, FromHost::Electron))
            .await
            .map_err(|_| invalid(Failure::Network))?
            .map_err(invalid)?;
        self.size
            .store(next.as_ref().map_or(0, |o| o.asset.size), Ordering::Relaxed);
        let version = next.as_ref().map(|o| o.version.to_string());
        *self.offer.lock().map_err(|_| invalid(Failure::Metadata))? = next;
        Ok(version)
    }

    #[napi]
    pub async fn download(&self) -> Result<()> {
        let offer = self
            .offer
            .lock()
            .map_err(|_| invalid(Failure::Metadata))?
            .clone()
            .ok_or_else(|| invalid(Failure::Metadata))?;
        let directory = self.directory.clone();
        let transfer = Arc::clone(&self.transfer);
        transfer.bytes.store(0, Ordering::Relaxed);
        tokio::task::spawn_blocking(move || feed::download(offer, &directory, &transfer))
            .await
            .map_err(|_| invalid(Failure::Disk))?
            .map_err(invalid)?;
        Ok(())
    }

    #[napi]
    pub fn percent(&self) -> u32 {
        let total = self.size.load(Ordering::Relaxed);
        let bytes = self.transfer.bytes.load(Ordering::Relaxed).min(total);
        (u128::from(bytes) * 100)
            .checked_div(u128::from(total))
            .unwrap_or(0) as u32
    }

    #[napi]
    pub fn cancel(&self) {
        self.transfer.cancel.store(true, Ordering::Relaxed);
    }

    /// Revalidates the offered package and starts the native platform installer.
    /// A successful Linux exec replaces the calling process.
    #[napi]
    pub async fn handoff(&self) -> Result<()> {
        let offer = self
            .offer
            .lock()
            .map_err(|_| invalid(Failure::Metadata))?
            .clone()
            .ok_or_else(|| invalid(Failure::Metadata))?;
        let ready = Ready {
            path: self.directory.join(&offer.asset.name),
            offer,
        };
        tokio::task::spawn_blocking(move || feed::handoff(&ready, FromHost::Electron))
            .await
            .map_err(|_| invalid(Failure::Shutdown))?
            .map_err(invalid)
    }
}

#[cfg(test)]
mod bridge_tests {
    use super::*;

    #[tokio::test]
    async fn handoff_rechecks_the_offered_artifact_after_download() {
        let dir = tempfile::tempdir().unwrap();
        let version = env!("CARGO_PKG_VERSION");
        assert!(NativeMigration::new("invalid".into(), dir.path().display().to_string()).is_err());
        let bridge =
            NativeMigration::new(version.into(), dir.path().display().to_string()).unwrap();
        assert!(bridge.handoff().await.is_err());
        let filename = "offer.bin";
        *bridge.offer.lock().unwrap() = Some(Offer {
            version: Version::new(2, 0, 0),
            asset: feed::Asset {
                name: filename.into(),
                size: 3,
                sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            },
        });
        let path = dir.path().join(filename);
        std::fs::write(&path, b"bad").unwrap();
        assert!(bridge.handoff().await.is_err());
    }
}
