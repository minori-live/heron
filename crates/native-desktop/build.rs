use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    release_version();
    let entry = "ui/App.tsx";
    println!("cargo:rerun-if-changed={entry}");
    let source = fs::read_to_string(entry)?;
    // The entry imports only NSH runtime modules and the host's registered UI set.
    // Building a single ES module keeps the CLI and Node out of native packaging.
    let js = nsh_bundler::compile_module(entry, &source, &[])?;
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output directory")?);
    fs::write(out.join("heron.js"), js)?;
    Ok(())
}

fn release_version() {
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
