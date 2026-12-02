use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Network,
    Metadata,
    Integrity,
    Disk,
    Cancelled,
    Shutdown,
    Install,
}
impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Network => "The update server could not be reached",
            Self::Metadata => "The update metadata is invalid",
            Self::Integrity => "The downloaded installer failed verification",
            Self::Disk => "The update could not be saved",
            Self::Cancelled => "Download cancelled",
            Self::Shutdown => "Audio shutdown did not complete",
            Self::Install => "The installer could not be started",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Feed {
    schema_version: u32,
    version: String,
    assets: BTreeMap<String, Asset>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: Version,
    pub asset: Asset,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub offer: Offer,
    pub path: PathBuf,
}

#[derive(Default)]
pub struct Transfer {
    pub cancel: AtomicBool,
    pub bytes: std::sync::atomic::AtomicU64,
}

pub fn platform() -> Option<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some(("windows-x64", "Windows-AMD64.exe")),
        ("macos", "x86_64" | "aarch64") => Some(("macos-universal", "Darwin-universal.dmg")),
        ("linux", "x86_64") => Some(("linux-x64", "x86_64.AppImage")),
        ("linux", "aarch64") => Some(("linux-arm64", "aarch64.AppImage")),
        _ => None,
    }
}
pub fn channel(v: &Version) -> Result<&'static str, Failure> {
    if !v.build.is_empty() {
        return Err(Failure::Metadata);
    }
    if v.pre.is_empty() {
        return Ok("latest");
    }
    match v.pre.as_str().split_once('.') {
        Some((name, n)) if n.parse::<u64>().is_ok() && n.bytes().all(|c| c.is_ascii_digit()) => {
            match name {
                "alpha" => Ok("alpha"),
                "beta" => Ok("beta"),
                "rc" => Ok("rc"),
                _ => Err(Failure::Metadata),
            }
        }
        _ => Err(Failure::Metadata),
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FromHost {
    Native,
    Electron,
}

fn parse(
    bytes: &[u8],
    current: &Version,
    platform: (&str, &str),
    host: FromHost,
) -> Result<Option<Offer>, Failure> {
    let feed: Feed = serde_json::from_slice(bytes).map_err(|_| Failure::Metadata)?;
    let version = Version::parse(&feed.version).map_err(|_| Failure::Metadata)?;
    let from = channel(current)?;
    let to = channel(&version)?;
    if feed.schema_version != 1
        || !(from == to || to == "latest" || (from == "alpha" && to == "beta"))
    {
        return Err(Failure::Metadata);
    }
    if version < *current || (version == *current && host == FromHost::Native) {
        return Ok(None);
    }
    let asset = feed.assets.get(platform.0).ok_or(Failure::Metadata)?;
    if asset.name != format!("Heron-Native-{version}-{}", platform.1)
        || asset.size == 0
        || asset.size > 8 * 1024 * 1024 * 1024
        || asset.sha256.len() != 64
        || !asset
            .sha256
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(Failure::Metadata);
    }
    Ok(Some(Offer {
        version,
        asset: asset.clone(),
    }))
}
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .into()
}
pub fn check(current: &Version, host: FromHost) -> Result<Option<Offer>, Failure> {
    let platform = platform().ok_or(Failure::Metadata)?;
    let url = format!(
        "https://heron.minori.live/updates/native/{}.json",
        channel(current)?
    );
    fetch(&agent(), &url, current, platform, host)
}
fn fetch(
    agent: &ureq::Agent,
    url: &str,
    current: &Version,
    platform: (&str, &str),
    host: FromHost,
) -> Result<Option<Offer>, Failure> {
    let mut body = agent
        .get(url)
        .call()
        .map_err(|_| Failure::Network)?
        .into_body();
    let bytes = body
        .with_config()
        .limit(32 * 1024)
        .read_to_vec()
        .map_err(|_| Failure::Metadata)?;
    parse(&bytes, current, platform, host)
}
fn copy_verified(
    mut source: impl Read,
    mut dest: impl Write,
    asset: &Asset,
    transfer: &Transfer,
) -> Result<(), Failure> {
    let mut digest = Sha256::new();
    let mut count = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        if transfer.cancel.load(Ordering::Relaxed) {
            return Err(Failure::Cancelled);
        }
        let n = source.read(&mut buf).map_err(|_| Failure::Network)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > asset.size {
            return Err(Failure::Integrity);
        }
        dest.write_all(&buf[..n]).map_err(|_| Failure::Disk)?;
        digest.update(&buf[..n]);
        transfer.bytes.store(count, Ordering::Relaxed);
    }
    let actual: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if count != asset.size || actual != asset.sha256 {
        return Err(Failure::Integrity);
    }
    Ok(())
}
impl Ready {
    pub fn verify(&self) -> Result<(), Failure> {
        let file = std::fs::File::open(&self.path).map_err(|_| Failure::Disk)?;
        copy_verified(file, io::sink(), &self.offer.asset, &Transfer::default())
    }
}
fn stage(offer: Offer, dir: &Path, body: impl Read, transfer: &Transfer) -> Result<Ready, Failure> {
    std::fs::create_dir_all(dir).map_err(|_| Failure::Disk)?;
    let ready = Ready {
        path: dir.join(&offer.asset.name),
        offer,
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| Failure::Disk)?;
    copy_verified(body, &mut tmp, &ready.offer.asset, transfer)?;
    tmp.as_file().sync_all().map_err(|_| Failure::Disk)?;
    if transfer.cancel.load(Ordering::Relaxed) {
        return Err(Failure::Cancelled);
    }
    tmp.persist(&ready.path).map_err(|_| Failure::Disk)?;
    Ok(ready)
}
pub fn download(offer: Offer, dir: &Path, transfer: &Transfer) -> Result<Ready, Failure> {
    let ready = Ready {
        path: dir.join(&offer.asset.name),
        offer: offer.clone(),
    };
    if ready.path.is_file() && ready.verify().is_ok() {
        if transfer.cancel.load(Ordering::Relaxed) {
            return Err(Failure::Cancelled);
        }
        return Ok(ready);
    }
    let url = format!(
        "https://github.com/minori-live/heron/releases/download/v{}/{}",
        offer.version, offer.asset.name
    );
    let mut body = agent()
        .get(url)
        .call()
        .map_err(|_| Failure::Network)?
        .into_body();
    stage(offer, dir, body.as_reader(), transfer)
}

#[cfg(test)]
mod tests;
