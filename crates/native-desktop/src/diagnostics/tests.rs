use super::*;

#[test]
fn revoked_epoch_dumps_are_unavailable_to_later_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let none = Consent::read(path);
    assert!(none.epoch().is_none());
    let first = Consent::commit(path, true).unwrap();
    let first_epoch = first.epoch().unwrap();
    prepare(path, Some(first_epoch)).unwrap();
    let old = path
        .join("crash-reports")
        .join(first_epoch)
        .join("queued.dmp");
    fs::write(&old, b"previous epoch").unwrap();
    Consent::commit(path, false).unwrap();
    let next = Consent::commit(path, true).unwrap();
    assert_ne!(first_epoch, next.epoch().unwrap());
    prepare(path, next.epoch()).unwrap();
    assert!(!old.exists());
    fs::write(
        path.join("diagnostics.json"),
        br#"{"diagnosticsEnabled":true,"diagnosticsConsentEpoch":"../other"}"#,
    )
    .unwrap();
    assert!(Consent::read(path).epoch().is_none());
    fs::write(
        path.join("diagnostics.json"),
        br#"{"diagnosticsEnabled":true}"#,
    )
    .unwrap();
    assert_eq!(Consent::read(path).epoch(), Some("legacy"));
    assert!(!release_authority(path));
}

#[test]
#[ignore = "child process of the localhost diagnostics smoke harness"]
fn crash_child() {
    let Ok(port) = std::env::var("HERON_TEST_INGEST_PORT") else {
        return;
    };
    let port = port.parse::<u16>().unwrap();
    let database = PathBuf::from(std::env::var_os("HERON_TEST_CRASH_CACHE").unwrap());
    let bin = PathBuf::from(std::env::var_os("HERON_TEST_DIAGNOSTICS_BIN").unwrap());
    assert!(database.is_absolute() && bin.is_absolute());
    let dsn = format!("http://0123456789abcdef0123456789abcdef@127.0.0.1:{port}/42");
    let sdk = Sdk::start(&bin, &database, &dsn).unwrap();
    println!("HERON_TEST_SDK_READY");
    if std::env::var_os("HERON_TEST_REVOKE").is_some() {
        sdk.revoke();
    }
    if std::env::var_os("HERON_TEST_CRASH").is_some() {
        // SAFETY: the test-specific symbol deliberately terminates this spawned
        // process, which has a local receiver and a private empty crash cache.
        unsafe {
            let lib = libloading::Library::new(sdk::library_path(&bin)).unwrap();
            let crash = lib
                .get::<unsafe extern "C" fn()>(b"heron_local_smoke_crash\0")
                .unwrap();
            crash();
        }
        panic!("expected test child to terminate");
    }
}
