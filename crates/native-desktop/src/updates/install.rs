use super::feed::{Failure, Ready};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Command;

pub(super) fn handoff(ready: &Ready) -> Result<(), Failure> {
    ready.verify()?;
    #[cfg(windows)]
    {
        use nsh_platform_windows::windows::{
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
        replace_appimage(ready, &image, |path| {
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
    let backup = parent.join(format!(
        "{name}.{}.previous.AppImage",
        env!("CARGO_PKG_VERSION")
    ));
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
        replace_appimage(&ready, &image, |_| Err(std::io::Error::other("fixture"))),
        Err(Failure::Install)
    );
    assert_eq!(std::fs::read(&image).unwrap(), old);
    replace_appimage(&ready, &image, |p| {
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
