use super::feed::{Failure, FromHost, Ready};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Command;

pub fn handoff(ready: &Ready, from: FromHost) -> Result<(), Failure> {
    ready.verify()?;
    #[cfg(not(target_os = "linux"))]
    let _ = from;
    #[cfg(windows)]
    {
        use windows::{
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            core::{HSTRING, PCWSTR, w},
        };
        let installer = HSTRING::from(ready.path.as_os_str());
        // SAFETY: all UTF-16 strings live through this call. The shell runs the
        // verified executable and can display the installer's elevation prompt.
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &installer,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(Failure::Install);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/open")
            .arg(&ready.path)
            .status()
            .map_err(|_| Failure::Install)?;
        if !status.success() {
            return Err(Failure::Install);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let source = std::env::var_os("APPIMAGE").ok_or(Failure::Install)?;
        let image = std::fs::canonicalize(source).map_err(|_| Failure::Install)?;
        replace_appimage(ready, &image, from, |path| {
            use std::os::unix::process::CommandExt;
            let mut child = Command::new(path);
            child
                .env_remove("APPIMAGE")
                .env_remove("APPDIR")
                .env_remove("ARGV0");
            if let (Some(dir), Some(value)) = (
                std::env::var_os("APPDIR"),
                std::env::var_os("LD_LIBRARY_PATH"),
            ) {
                let paths = std::env::split_paths(&value).filter(|p| !p.starts_with(&dir));
                let value = std::env::join_paths(paths).map_err(std::io::Error::other)?;
                child.env("LD_LIBRARY_PATH", value);
            }
            // Replace this process after audio shutdown so that the new host
            // opens the profile, single-instance lock and device exactly once.
            Err(child.exec())
        })?;
    }
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
fn replace_appimage(
    ready: &Ready,
    image: &std::path::Path,
    from: FromHost,
    launch: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
) -> Result<(), Failure> {
    use std::io::Read;
    let parent = image.parent().ok_or(Failure::Install)?;
    let mut old = std::fs::File::open(image).map_err(|_| Failure::Install)?;
    let mut magic = [0u8; 11];
    old.read_exact(&mut magic).map_err(|_| Failure::Install)?;
    if &magic[..4] != b"\x7fELF" || &magic[8..] != b"AI\x02" {
        return Err(Failure::Install);
    }
    drop(old);
    let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| Failure::Install)?;
    let mut next = std::fs::File::open(&ready.path).map_err(|_| Failure::Disk)?;
    std::io::copy(&mut next, &mut staged).map_err(|_| Failure::Disk)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))
            .map_err(|_| Failure::Disk)?;
    }
    staged.as_file().sync_all().map_err(|_| Failure::Disk)?;
    Ready {
        offer: ready.offer.clone(),
        path: staged.path().to_owned(),
    }
    .verify()?;
    let name = image.file_name().ok_or(Failure::Install)?.to_string_lossy();
    let version = env!("CARGO_PKG_VERSION");
    let backup = parent.join(match from {
        FromHost::Electron => format!("{name}.{version}.electron.previous.AppImage"),
        FromHost::Native => format!("{name}.{version}.previous.AppImage"),
    });
    // Both names stay on the same filesystem. Preserve a runnable previous image
    // before publishing the verified one at the existing desktop shortcut's path.
    std::fs::hard_link(image, &backup).map_err(|_| Failure::Install)?;
    if staged.persist(image).is_err() {
        let _ = std::fs::remove_file(&backup);
        return Err(Failure::Install);
    }
    #[cfg(unix)]
    let committed = std::fs::File::open(parent).and_then(|f| f.sync_all());
    #[cfg(not(unix))]
    let committed = Ok(());
    if committed.and_then(|()| launch(image)).is_err() {
        std::fs::rename(&backup, image).map_err(|_| Failure::Install)?;
        return Err(Failure::Install);
    }
    Ok(())
}

#[test]
fn same_tag_migration_and_next_native_update_preserve_both_appimages() {
    use super::feed::{Asset, Offer};
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("Heron.AppImage");
    let original = b"\x7fELF\0\0\0\0AI\x02electron";
    std::fs::write(&image, original).unwrap();
    let native = b"\x7fELF\0\0\0\0AI\x02native";
    let next = b"\x7fELF\0\0\0\0AI\x02next";
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let later = semver::Version::new(current.major, current.minor, current.patch + 1);
    for (version, bytes, host) in [
        (current.clone(), native.as_slice(), FromHost::Electron),
        (later, next.as_slice(), FromHost::Native),
    ] {
        let path = dir.path().join("staged");
        std::fs::write(&path, bytes).unwrap();
        let ready = Ready {
            path,
            offer: Offer {
                version,
                asset: Asset {
                    name: "Heron.AppImage".into(),
                    size: bytes.len() as u64,
                    sha256: Sha256::digest(bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect(),
                },
            },
        };
        replace_appimage(&ready, &image, host, |destination| {
            assert_eq!(std::fs::read(destination)?, bytes);
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(std::fs::read(&image).unwrap(), next);
    assert_eq!(
        std::fs::read(dir.path().join(format!(
            "Heron.AppImage.{current}.electron.previous.AppImage"
        )))
        .unwrap(),
        original
    );
    assert_eq!(
        std::fs::read(
            dir.path()
                .join(format!("Heron.AppImage.{current}.previous.AppImage"))
        )
        .unwrap(),
        native
    );
}

#[test]
fn appimage_handoff_rolls_back_a_failed_launch_and_retains_the_prior_version() {
    use super::feed::{Asset, Offer};
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("Heron.AppImage");
    let old = b"\x7fELF\0\0\0\0AI\x02previous";
    std::fs::write(&image, old).unwrap();
    let ready = Ready {
        offer: Offer {
            version: semver::Version::new(2, 0, 0),
            asset: Asset {
                name: "new.AppImage".into(),
                size: 3,
                sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            },
        },
        path: dir.path().join("download"),
    };
    std::fs::write(&ready.path, b"abc").unwrap();
    assert_eq!(
        replace_appimage(&ready, &image, FromHost::Native, |_| Err(
            std::io::Error::other("fixture")
        )),
        Err(Failure::Install)
    );
    assert_eq!(std::fs::read(&image).unwrap(), old);
    replace_appimage(&ready, &image, FromHost::Native, |p| {
        assert_eq!(std::fs::read(p)?, b"abc");
        Ok(())
    })
    .unwrap();
    let backup = dir.path().join(format!(
        "Heron.AppImage.{}.previous.AppImage",
        env!("CARGO_PKG_VERSION")
    ));
    assert_eq!(std::fs::read(backup).unwrap(), old);
}
