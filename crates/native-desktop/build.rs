use std::env;

fn main() {
    for key in [
        "HERON_NATIVE_RELEASE_BUILD",
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    println!("cargo:rerun-if-changed=../../VERSION");
    if env::var("HERON_NATIVE_RELEASE_BUILD").as_deref() != Ok("true") {
        return;
    }
    let version = include_str!("../../VERSION").trim();
    assert_eq!(
        env!("CARGO_PKG_VERSION"),
        version,
        "Native release version mismatch"
    );
    assert_eq!(
        env::var("GITHUB_EVENT_NAME").as_deref(),
        Ok("push"),
        "Native updates require a tag push"
    );
    assert_eq!(
        env::var("GITHUB_REF").as_deref(),
        Ok(format!("refs/tags/v{version}").as_str()),
        "Native release tag mismatch"
    );
    println!("cargo:rustc-env=HERON_NATIVE_UPDATE_VERSION={version}");
}
