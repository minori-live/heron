use super::super::{Launch, bundle, registries};
use crate::{audio::AudioSession, diagnostics::Diagnostics};
use nsh_core::{
    Points, Size,
    platform::{Idiom, Os},
};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, MemoryStorage};
use std::{env, path::Path, process::Command, time::Duration};

const CHILD_PROJECT: &str = "HERON_TSX_SMOKE_PROJECT";
const WAIT: Duration = Duration::from_secs(20);

#[test]
fn tsx_welcome_creates_studio_and_live_projects() {
    if let Some(path) = env::var_os(CHILD_PROJECT) {
        create_from_welcome(Path::new(&path)).unwrap();
        return;
    }
    // Profiles and the audio host are process-wide. Keep both out of the
    // user's account and out of the other tests in this binary.
    for name in ["Sketch.hrs", "Show.hrl"] {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(name);
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "app::surface::tests::smoke::tsx_welcome_creates_studio_and_live_projects",
                "--nocapture",
            ])
            .env(CHILD_PROJECT, &path)
            .env("APPDATA", home.path())
            .env("LOCALAPPDATA", home.path())
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .status()
            .unwrap();
        assert!(status.success(), "{name} failed with {status}");
        assert!(path.is_file(), "{name} was not created");
    }
}

fn create_from_welcome(path: &Path) -> Result<(), String> {
    let audio = AudioSession::start().map_err(|e| e.to_string())?;
    let mut config = EngineConfig::new(bundle());
    config.ui_sets = registries(Launch {
        audio: audio.clone(),
        diagnostics: Diagnostics::start(),
        initial: None,
        live: false,
        handoff: Default::default(),
    });
    // Use the explicit desktop Window path on every test host.
    config.environment.os = Os::Linux;
    config.environment.idiom = Idiom::Desktop;
    // Match the TSX Window so the headless host can reach the far right tools.
    config.viewport = Size::new(Points(1120.), Points(740.));
    config.header_heights = nsh_core::NO_NATIVE_HEADER;
    config.data_dir = Some(path.parent().unwrap().join("nsh"));
    config.storage = Some(MemoryStorage::new([
        ("welcome-complete".into(), "true".into()),
        ("studio-tour-auto".into(), "false".into()),
        ("language".into(), "en-US".into()),
        ("audio-plugin-catalog".into(), "[]".into()),
    ]));
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for_within("label:Open a project", WAIT)?;
    app.on_pick_save_path(Some(path.to_owned()))?;
    if path.extension().is_some_and(|ext| ext == "hrs") {
        app.press("label:New Studio")?;
        app.wait_for_within("label:Piano roll", WAIT)?;
        app.press("label:Global Tracks")?;
        app.wait_for_within("text:Audio 1", WAIT)?;
        // A single empty format-0 track is enough to preview a mapping.
        let midi = path.with_extension("mid");
        std::fs::write(
            &midi,
            b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk\0\0\0\x04\0\xff\x2f\0",
        )
        .map_err(|e| e.to_string())?;
        app.on_pick_paths(vec![midi])?;
        app.press("label:Media browser")?;
        app.wait_for_within("label:Import MIDI", WAIT)?;
        app.press("label:Import MIDI")?;
        app.wait_for_within("text:No instrument assigned", WAIT)?;
        app.press("label:MIDI Track 1 target")?;
        app.press("text:Ignore")?;
        app.wait_for_gone("text:New Instrument track", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("label:MIDI Track 1 target", WAIT)?;
        app.press("label:Media browser")?;
        // Opening the list must focus its query. Enter commits the filtered
        // source to the channel and dismisses the entire picker.
        app.press("label:IN 1–2")?;
        app.press_keys(&["i", "n", "space", "8"])?;
        app.wait_for_within("text:IN 8", WAIT)?;
        app.press_key("enter")?;
        app.wait_for_gone("label:Search inputs", WAIT)?;
        app.wait_for_within("label:IN 8", WAIT)?;
        app.press("label:Add send · Audio 1")?;
        app.press_keys(&["b", "u", "s", "space", "2", "5", "6"])?;
        app.wait_for_within("text:BUS 256", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_within("text:Stereo", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("label:Search destinations", WAIT)?;
        app.press("label:Add send · Audio 1")?;
        app.press("text:Mono")?;
        app.press("text:BUS 1–16")?;
        app.press("text:BUS 3")?;
        app.wait_for_gone("label:Search destinations", WAIT)?;
        app.wait_for_within("label:BUS 3", WAIT)?;
        app.press("label:Add audio")?;
        let edited = format!("text:{} •", path.file_stem().unwrap().to_string_lossy());
        app.wait_for_within(&edited, WAIT)?;
        app.wait_for_within("text:Audio 2", WAIT)?;
        app.right_click("label:Track · Audio 1")?;
        app.press("label:Rename")?;
        app.wait_for_within("label:Track name", WAIT)?;
        app.press_key("escape")?;
        app.press_window_close("workspace")?;
        app.wait_for_within("label:Don't save", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("label:Don't save", WAIT)?;
        app.press_window_close("workspace")?;
        app.wait_for_within("label:Don't save", WAIT)?;
        app.press("label:Cancel")?;
        app.wait_for_gone("label:Don't save", WAIT)?;
        app.press("text:File")?;
        app.press("text:Bounce output")?;
        app.wait_for_within("label:File format", WAIT)?;
        // A new Studio timeline ends at bar 16 even without any clips.
        app.wait_for_within(
            "text:Bars are 1-based and inclusive; the end is the bar line after bar 16 at most.",
            WAIT,
        )?;
        app.press("label:File format")?;
        app.press("text:MP3")?;
        app.wait_for_within("label:Bitrate mode", WAIT)?;
        app.press("label:Bitrate mode")?;
        app.press("text:VBR")?;
        app.wait_for_within("label:VBR quality", WAIT)?;
        app.wait_for_within("label:Choose location & bounce", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("label:Choose location & bounce", WAIT)?;
        app.wait_for_within("label:Piano roll", WAIT)?;
        app.press("label:Piano roll")?;
        app.wait_for_within("text:Velocity lane", WAIT)?;
        app.press("label:Snap resolution")?;
        app.press("text:1/8 T")?;
        app.wait_for_gone("text:1/32 T", WAIT)?;
        app.wait_for_within("text:1/8 T", WAIT)?;
    } else {
        app.press("label:New Live")?;
        app.wait_for_within("text:Start Perform", WAIT)?;
        app.press("text:Add Set")?;
        app.wait_for_within("label:Name", WAIT)?;
        app.press_keys(&["s", "e", "t"])?;
        app.press("label:Cancel")?;
        app.wait_for_gone("label:Name", WAIT)?;
        app.press("text:Audio & MIDI devices")?;
        app.wait_for_within("label:Sample rate", WAIT)?;
        app.press("label:Sample rate")?;
        app.press("text:96000 Hz")?;
        app.press("label:MIDI inputs and mappings")?;
        app.wait_for_within("label:Refresh MIDI ports", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_within("label:Save device setup", WAIT)?;
        app.wait_for_within("text:96000 Hz", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("label:Save device setup", WAIT)?;
    }
    drop(app);
    audio.host.close_and_wait().map_err(|e| e.to_string())
}
