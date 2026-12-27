use super::*;
use heron_dsp_runtime::protocol::{PluginFormat, PluginLocator};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root_with};

fn effect_choice(modes: Vec<Mode>) -> Choice {
    Choice {
        name: "Heron Gain".into(),
        vendor: "Heron".into(),
        categories: vec!["Dynamics".into()],
        modes,
        instrument: false,
        locator: PluginLocator {
            format: PluginFormat::Vst3,
            artifact_path: "gain.vst3".into(),
            native_id: "gain".into(),
        },
        builtin: None,
        ara_factory_class_id: None,
        audio: Default::default(),
    }
}

#[test]
fn mono_only_effect_gets_hosted_layouts_only_when_the_processor_allows_them() {
    crate::tasks::run_ui_test(|| async {
        let mut choice = effect_choice(vec![Mode::Mono]);
        let stereo = Plugin::new(choice.clone(), false).unwrap();
        assert!(stereo.selection(Mode::Stereo).is_none());
        assert_eq!(
            stereo.selection(Mode::DualMono).unwrap().audio.mode,
            Mode::DualMono
        );
        let mono = Plugin::new(choice.clone(), true).unwrap();
        assert!(
            mono.selection(Mode::MonoToStereo)
                .unwrap()
                .audio
                .duplicate_mono_output
        );
        choice.ara_factory_class_id = Some("factory".into());
        assert!(Plugin::new(choice.clone(), false).is_none());
        choice.ara_factory_class_id = None;
        choice.locator.format = PluginFormat::Clap;
        assert!(Plugin::new(choice, false).is_none());
    });
}

#[derive(Clone, PartialEq, Props)]
pub struct PickerProps {}

#[component]
fn Picker(_props: PickerProps) -> impl IntoElement {
    let selected = signal(String::new());
    view()
        .w(px(110.))
        .child(text(move || selected.get()))
        .child(strip::picker_popup(
            strip::empty_slot("Add effect".into(), false),
            move || {
                from_choices(
                    vec![effect_choice(vec![Mode::Stereo, Mode::Mono])],
                    false,
                    move |c| {
                        selected.set(format!("{} · {}", c.locator.native_id, badge(c.audio.mode)))
                    },
                )
                .into_element()
            },
        ))
}

#[test]
fn accepting_the_highlighted_search_result_and_browsing_apply_the_same_layout() {
    for search in [true, false] {
        let mut config = EngineConfig::new(windowed_root_with::<Picker>(|| PickerProps {}));
        config.viewport = nsh_core::Size::new(px(1040.), px(720.));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("label:Add effect").unwrap();
        app.press("label:Add effect").unwrap();
        app.wait_for("text:Heron").unwrap();
        if search {
            app.type_text("text:Search plug-ins", "gain").unwrap();
            app.wait_for("text:Dual mono").unwrap();
            app.press_key("down").unwrap();
            app.press_key("enter").unwrap();
        } else {
            app.press("text:Heron").unwrap();
            app.wait_for("text:Heron Gain").unwrap();
            app.press("text:Heron Gain").unwrap();
            app.wait_for("text:Dual mono").unwrap();
            app.press("text:Dual mono").unwrap();
        }
        app.wait_for("text:gain · 2×M").unwrap();
    }
}
