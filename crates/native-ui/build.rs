use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

const CSS: &str = "../../assets/styles/tokens.css";
const DOMAIN: &str = "../../assets/styles/domain-palette.css";
const ROLES: &[(&str, &str)] = &[
    ("daw_meter_well", "daw-meter-well"),
    ("daw_meter_safe", "daw-meter-safe"),
    ("daw_meter_warning", "daw-meter-warning"),
    ("daw_meter_clip", "daw-meter-clip"),
    ("daw_hover", "daw-surface-hover"),
    ("daw_panel", "daw-surface-panel"),
    ("daw_surface", "daw-surface"),
    ("daw_raised", "daw-surface-raised"),
    ("daw_canvas", "daw-canvas"),
    ("emphasis", "color-emphasis"),
    ("emphasis_hover", "color-emphasis-hover"),
    ("emphasis_text", "color-emphasis-text"),
    ("danger", "color-danger"),
    ("danger_text", "color-danger-text"),
    ("danger_hover", "color-danger-hover"),
    ("warning_fill", "color-warning"),
    ("action_text", "color-action-text"),
    ("action_hover", "color-action-hover"),
    ("daw_text", "daw-text"),
    ("meter_well", "daw-meter-well"),
    ("data_control", "daw-control"),
    ("mix_surface", "domain-mixer-surface"),
    ("mix_section", "domain-mixer-section"),
    ("mix_divider", "domain-mixer-divider"),
    ("mix_edge", "domain-mixer-strip-edge"),
    ("mix_aux", "domain-mixer-strip-aux"),
    ("mix_master", "domain-mixer-strip-master"),
    ("mix_selected", "domain-mixer-strip-selected"),
    ("mix_automation", "domain-mixer-automation-ink"),
    ("face_empty", "domain-face-empty-fill"),
    ("face_empty_edge", "domain-face-empty-border"),
    ("face_empty_ink", "domain-face-empty-ink"),
    ("face_send_top", "domain-face-send-top"),
    ("face_send_bottom", "domain-face-send-bottom"),
    ("face_send_edge", "domain-face-send-border"),
    ("face_send_ink", "domain-face-send-ink"),
    ("face_audio_top", "domain-face-audio-top"),
    ("face_audio_bottom", "domain-face-audio-bottom"),
    ("face_audio_edge", "domain-face-audio-border"),
    ("face_instrument_top", "domain-face-instrument-top"),
    ("face_instrument", "domain-face-instrument-bottom"),
    ("face_instrument_edge", "domain-face-instrument-border"),
    ("face_bypassed_top", "domain-face-bypassed-top"),
    ("face_bypassed_bottom", "domain-face-bypassed-bottom"),
    ("face_bypassed_edge", "domain-face-bypassed-border"),
    ("face_bypassed_ink", "domain-face-bypassed-ink"),
    ("face_failed_top", "domain-face-failed-top"),
    ("face_failed_bottom", "domain-face-failed-bottom"),
    ("face_failed_edge", "domain-face-failed-border"),
    ("face_failed_ink", "domain-face-failed-ink"),
    ("face_neutral", "domain-face-neutral-bottom"),
    ("face_neutral_edge", "domain-face-neutral-border"),
    ("lane", "daw-lane"),
    ("lane_stripe", "daw-lane-stripe"),
    ("grid_line", "daw-grid-line"),
    ("ruler", "daw-ruler"),
    ("track_header", "daw-track-header"),
    ("track_selected", "daw-track-header-selected"),
    ("tempo_lane", "domain-lane-tempo"),
    ("meter_lane", "domain-lane-meter"),
    ("key_lane", "domain-lane-key"),
    ("wave_peak", "domain-waveform-peak"),
    ("wave_guide", "domain-waveform-guide"),
    ("clip_body", "domain-clip-body-top"),
    ("clip_bottom", "domain-clip-body-bottom"),
    ("clip_ink", "domain-clip-ink"),
    ("canvas", "color-canvas"),
    ("sunken", "color-canvas-subtle"),
    ("workspace", "daw-workspace"),
    ("surface", "color-surface"),
    ("raised", "color-surface-raised"),
    ("hover", "color-surface-hover"),
    ("border", "color-border"),
    ("strong", "color-border-strong"),
    ("text", "color-text"),
    ("muted", "color-text-muted"),
    ("subtle", "color-text-subtle"),
    ("faint", "color-text-faint"),
    ("action", "color-action"),
    ("accent", "color-accent"),
    ("record", "signal-record"),
    ("midi", "signal-midi"),
    ("meter", "signal-meter-safe"),
    ("warning", "signal-meter-warning"),
    ("mute", "signal-mixer-mute"),
    ("pan", "signal-mixer-pan"),
    ("input", "signal-mixer-input"),
    ("inverse", "color-text-inverse"),
    ("focus", "color-focus"),
];

fn declarations(block: &str) -> BTreeMap<&str, &str> {
    block
        .lines()
        .filter_map(|line| {
            let (key, value) = line.trim().strip_prefix("--ui-")?.split_once(':')?;
            Some((key, value.trim().strip_suffix(';')?))
        })
        .collect()
}

fn resolve<'a>(colors: &BTreeMap<&str, &'a str>, mut name: &'a str) -> u32 {
    for _ in 0..colors.len() {
        let value = colors[name];
        if let Some(hex) = value.strip_prefix('#') {
            return u32::from_str_radix(hex, 16).expect("six digit RGB design token");
        }
        name = value
            .strip_prefix("var(--ui-")
            .and_then(|v| v.strip_suffix(')'))
            .expect("native color role must resolve to an RGB color");
    }
    panic!("cyclic color token {name}")
}

fn main() {
    println!("cargo:rerun-if-changed={CSS}");
    let css = fs::read_to_string(CSS).expect("Heron UI design tokens");
    let (dark, light) = css
        .split_once("[data-theme=\"light\"] {")
        .expect("light theme");
    println!("cargo:rerun-if-changed={DOMAIN}");
    let domain = fs::read_to_string(DOMAIN).expect("Heron domain palette");
    let (domain_dark, domain_light) = domain
        .split_once("[data-theme=\"light\"] {")
        .expect("light domain palette");
    let mut dark = declarations(dark.split_once('}').expect("dark theme").0);
    dark.extend(declarations(domain_dark));
    let mut light_colors = dark.clone();
    light_colors.extend(declarations(light.split_once('}').expect("light theme").0));
    light_colors.extend(declarations(domain_light));
    let mut rust =
        String::from("#[derive(Debug, Copy, Clone, PartialEq, Eq)]\npub struct Palette {\n");
    for (field, _) in ROLES {
        writeln!(rust, "pub {field}: u32,").unwrap();
    }
    rust.push_str("}\n");
    for (name, colors) in [("DARK", dark), ("LIGHT", light_colors)] {
        writeln!(rust, "pub const {name}: Palette = Palette {{").unwrap();
        for (field, token) in ROLES {
            writeln!(rust, "{field}: {:#08x},", resolve(&colors, token)).unwrap();
        }
        rust.push_str("};\n");
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("palette.rs"),
        rust,
    )
    .unwrap();
}
