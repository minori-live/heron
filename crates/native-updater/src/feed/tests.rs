use super::*;
use std::net::TcpListener;

fn manifest(version: &str) -> Vec<u8> {
    serde_json::to_vec(
        &serde_json::json!({"schemaVersion":1,"version":version,"assets":{"linux-x64":{
            "name":format!("Heron-Native-{version}-x86_64.AppImage"),
            "size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        }}}),
    )
    .unwrap()
}
#[test]
fn native_channel_rejects_downgrades_and_other_installers() {
    let linux = ("linux-x64", "x86_64.AppImage");
    let current = Version::parse("1.0.0-beta.2").unwrap();
    assert!(
        parse(&manifest("1.0.0-beta.1"), &current, linux, FromHost::Native)
            .unwrap()
            .is_none()
    );
    assert!(parse(&manifest("1.0.0-rc.1"), &current, linux, FromHost::Native).is_err());
    assert!(
        parse(&manifest("1.0.0"), &current, linux, FromHost::Native)
            .unwrap()
            .is_some()
    );
    let stable = Version::parse("1.0.0").unwrap();
    assert!(parse(&manifest("2.0.0-beta.1"), &stable, linux, FromHost::Native).is_err());
    assert!(
        parse(
            &manifest("2.0.0"),
            &stable,
            ("windows-x64", "Windows-AMD64.exe"),
            FromHost::Native
        )
        .is_err()
    );
}

#[test]
fn same_tag_migrates_electron_once_without_reinstalling_native_or_downgrading() {
    let linux = ("linux-x64", "x86_64.AppImage");
    let current = Version::new(1, 1, 0);
    let same = manifest("1.1.0");
    assert!(
        parse(&same, &current, linux, FromHost::Electron)
            .unwrap()
            .is_some()
    );
    assert!(
        parse(&same, &current, linux, FromHost::Native)
            .unwrap()
            .is_none()
    );
    assert!(
        parse(&manifest("1.0.9"), &current, linux, FromHost::Electron)
            .unwrap()
            .is_none()
    );
    assert!(
        parse(
            &manifest("1.2.0-beta.1"),
            &current,
            linux,
            FromHost::Electron
        )
        .is_err()
    );
}
#[test]
fn offline_and_interrupted_updates_preserve_prior_package_and_project() {
    let linux = ("linux-x64", "x86_64.AppImage");
    let current = Version::parse("1.0.0").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/feed", listener.local_addr().unwrap());
    drop(listener);
    let loopback = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .new_agent();
    assert_eq!(
        fetch(&loopback, &url, &current, linux, FromHost::Native),
        Err(Failure::Network)
    );
    let fixture = tempfile::tempdir().unwrap();
    let project = fixture.path().join("Show.hrs");
    let app = fixture.path().join("Heron.AppImage");
    std::fs::write(&project, b"project").unwrap();
    std::fs::write(&app, b"previous").unwrap();
    let cache = fixture.path().join("downloads");
    let offer = parse(&manifest("1.1.0"), &current, linux, FromHost::Native)
        .unwrap()
        .unwrap();
    let flag = Transfer::default();
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut peer, _) = socket.accept().unwrap();
        let mut request = [0; 512];
        assert!(peer.read(&mut request).unwrap() > 0);
        peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nab")
            .unwrap();
    });
    let mut response = loopback
        .get(format!("http://{addr}/installer"))
        .call()
        .unwrap()
        .into_body();
    assert!(stage(offer.clone(), &cache, response.as_reader(), &flag).is_err());
    server.join().unwrap();
    assert_eq!(
        stage(offer.clone(), &cache, &b"xyz"[..], &flag),
        Err(Failure::Integrity)
    );
    let cancelled = Transfer::default();
    cancelled.cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        stage(offer.clone(), &cache, &b"abc"[..], &cancelled),
        Err(Failure::Cancelled)
    );
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
    let ready = stage(offer, &cache, &b"abc"[..], &flag).unwrap();
    ready.verify().unwrap();
    std::fs::write(&ready.path, b"bad").unwrap();
    assert_eq!(ready.verify(), Err(Failure::Integrity));
    assert_eq!(std::fs::read(project).unwrap(), b"project");
    assert_eq!(std::fs::read(app).unwrap(), b"previous");
}
