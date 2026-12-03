use heron_dsp_runtime::protocol::{LiveMixerSendTap, PluginFormat, PluginLocator};
use heron_project_document::{
    OpenMode, RouteOwner, SendSettings, StudioDocument, StudioSend,
    studio_plugins::{PluginEdit, PluginSlot},
};

#[test]
fn adjacent_stereo_bus_lanes_reject_feedback_and_survive_an_empty_destination() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc =
        StudioDocument::create(&dir.path().join("lanes.hrs"), &dir.path().join("work")).unwrap();
    doc.add_channel("a", "Aux 1", "aux", 0, "a").unwrap();
    doc.add_channel("b", "Aux 2", "aux", 1, "b").unwrap();
    assert!(
        doc.set_aux_input("b", 256, true, 2, "outside-input")
            .is_err()
    );
    // AUX A listens to 1–2 and AUX B listens to 3–4. Only B receives the right lane.
    assert!(
        doc.route_mixer(RouteOwner::Channel, "b", "bus:2", true, 2, "cross-feedback")
            .is_err()
    );
    doc.route_mixer(RouteOwner::Channel, "audio-1", "bus:2", true, 2, "pair")
        .unwrap();
    doc.route_mixer(RouteOwner::Channel, "a", "bus:256", false, 3, "last")
        .unwrap();
    assert!(
        doc.route_mixer(RouteOwner::Channel, "a", "bus:256", true, 4, "outside")
            .is_err()
    );
    let channel = |doc: &StudioDocument, id: &str| {
        doc.channels()
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
    };
    assert_eq!(channel(&doc, "audio-1").output_id.as_deref(), Some("bus:2"));
    assert_eq!(channel(&doc, "a").output_id.as_deref(), Some("bus:256"));
    assert!(
        doc.set_aux_input("a", 256, false, 4, "input-feedback")
            .is_err()
    );
    doc.set_aux_input("a", 205, false, 4, "move-input").unwrap();
    assert_eq!(channel(&doc, "a").input_bus, Some(205));
    assert!(!channel(&doc, "a").bus_stereo);
    doc.undo(5, "undo-input").unwrap();
    assert_eq!(channel(&doc, "a").input_bus, Some(1));
    doc.route_mixer(RouteOwner::Channel, "a", "output-1-2", true, 6, "replace")
        .unwrap();
    doc.undo(7, "restore").unwrap();
    assert_eq!(channel(&doc, "a").output_id.as_deref(), Some("bus:256"));
    assert!(!doc.route_formats().unwrap().outputs["a"]);
}

#[test]
fn replacing_and_reordering_inserts_restore_the_chain_in_one_undo_each() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc =
        StudioDocument::create(&dir.path().join("mix.hrs"), &dir.path().join("working")).unwrap();
    let slot = |id: &str, slot: u32| PluginSlot {
        id: id.into(),
        name: id.into(),
        channel: "audio-1".into(),
        slot,
        instrument: false,
        locator: PluginLocator {
            format: PluginFormat::Clap,
            artifact_path: "fx.clap".into(),
            native_id: id.into(),
        },
        builtin: None,
        ara_factory_class_id: None,
        audio: Default::default(),
    };
    let chain = |d: &StudioDocument| {
        d.plugins()
            .unwrap()
            .into_iter()
            .filter(|p| p.slot.channel == "audio-1")
            .map(|p| p.slot.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(doc.history_availability().unwrap(), (false, false));
    doc.edit_plugin(&PluginEdit::Add(slot("one", 0)), 0, "first")
        .unwrap();
    doc.edit_plugin(&PluginEdit::Add(slot("two", 1)), 1, "second")
        .unwrap();
    let swap = PluginEdit::Swap {
        id: "one".into(),
        other: "two".into(),
    };
    doc.edit_plugin(&swap, 2, "swap").unwrap();
    assert_eq!(chain(&doc), ["two", "one"]);
    doc.edit_plugin(
        &PluginEdit::Replace {
            previous: "one".into(),
            slot: slot("new", 1),
        },
        3,
        "replace",
    )
    .unwrap();
    assert_eq!(chain(&doc), ["two", "new"]);
    assert_eq!(doc.history_availability().unwrap(), (true, false));
    doc.undo(4, "undo-replace").unwrap();
    assert_eq!(doc.history_availability().unwrap(), (true, true));
    assert_eq!(chain(&doc), ["two", "one"]);
    doc.undo(5, "undo-swap").unwrap();
    assert_eq!(chain(&doc), ["one", "two"]);
    doc.redo(6, "redo-swap").unwrap();
    doc.redo(7, "redo-replace").unwrap();
    assert_eq!(chain(&doc), ["two", "new"]);
    doc.move_insert("new", "audio-1", Some("two"), 8, "move-first")
        .unwrap();
    assert_eq!(chain(&doc), ["new", "two"]);
    doc.move_insert("two", "output-1-2", None, 9, "move-channel")
        .unwrap();
    assert_eq!(chain(&doc), ["new"]);
    assert!(
        doc.plugins()
            .unwrap()
            .iter()
            .any(|p| p.slot.channel == "output-1-2" && p.slot.id == "two" && p.slot.slot == 0)
    );
    doc.undo(10, "undo-cross-channel").unwrap();
    assert_eq!(chain(&doc), ["new", "two"]);
    assert!(
        doc.move_insert("two", "master", None, 11, "move-master")
            .is_err()
    );
    assert!(
        doc.move_insert("two", "output-1-2", Some("new"), 11, "wrong-chain")
            .is_err()
    );
}

#[test]
fn send_identity_includes_width_and_route_undo_restores_both_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.hrs");
    let working = dir.path().join("working");
    let mut doc = StudioDocument::create(&path, &working).unwrap();
    doc.add_channel("aux", "Return", "aux", 0, "aux").unwrap();
    let send = |id: &str| StudioSend {
        id: id.into(),
        source: "audio-1".into(),
        target: "aux".into(),
        settings: SendSettings {
            tap: LiveMixerSendTap::PostPan,
            level_db: -90.,
            enabled: true,
        },
    };
    doc.add_send(&send("legacy"), 1, "legacy").unwrap();
    doc.add_routed_send(&send("pair"), true, 2, "stereo")
        .unwrap();
    assert!(
        doc.add_routed_send(&send("dup"), false, 3, "duplicate")
            .is_err()
    );
    assert!(
        doc.route_mixer(RouteOwner::Send, "pair", "aux", false, 3, "clash")
            .is_err()
    );
    doc.route_mixer(
        RouteOwner::Send,
        "pair",
        "output-1-2",
        false,
        3,
        "to-output",
    )
    .unwrap();
    assert_eq!(doc.sends().unwrap()[1].target, "output-1-2");
    assert!(!doc.route_formats().unwrap().sends["pair"]);
    doc.undo(4, "undo-send").unwrap();
    assert_eq!(doc.sends().unwrap()[1].target, "aux");
    assert!(doc.route_formats().unwrap().sends["pair"]);
    doc.route_mixer(RouteOwner::Channel, "audio-1", "aux", false, 5, "to-bus")
        .unwrap();
    doc.save().unwrap();
    drop(doc);
    let mut doc = StudioDocument::open(&path, &working, OpenMode::Ask).unwrap();
    doc.undo(6, "undo-channel").unwrap();
    assert_eq!(
        doc.channels()
            .unwrap()
            .into_iter()
            .find(|c| c.id == "audio-1")
            .unwrap()
            .output_id
            .as_deref(),
        Some("output-1-2")
    );
    assert!(!doc.route_formats().unwrap().outputs.contains_key("audio-1"));
}
#[test]
fn removing_a_strip_restores_its_send_and_paired_hardware_without_overlapping_outputs() {
    use heron_project_document::StripSetting;
    let dir = tempfile::tempdir().unwrap();
    let mut doc =
        StudioDocument::create(&dir.path().join("mix.hrs"), &dir.path().join("work")).unwrap();
    doc.add_channel("phones", "Headphones", "output", 0, "out")
        .unwrap();
    assert_eq!(doc.mixer_settings().unwrap().hardware["phones"], 3);
    assert!(
        doc.set_strip_setting("phones", StripSetting::Hardware(1), 1, "collision")
            .is_err()
    );
    doc.set_strip_setting("phones", StripSetting::Hardware(7), 1, "assign")
        .unwrap();
    let send = StudioSend {
        id: "cue".into(),
        source: "audio-1".into(),
        target: "phones".into(),
        settings: SendSettings {
            tap: LiveMixerSendTap::Pre,
            level_db: -9.,
            enabled: true,
        },
    };
    doc.add_routed_send(&send, true, 2, "cue").unwrap();
    assert!(doc.remove_channel("phones", 3, "in-use").is_err());
    doc.remove_channel("audio-1", 3, "remove").unwrap();
    assert!(doc.sends().unwrap().is_empty());
    doc.undo(4, "undo").unwrap();
    assert_eq!(doc.sends().unwrap(), [send]);
    assert_eq!(doc.mixer_settings().unwrap().hardware["phones"], 7);
}
