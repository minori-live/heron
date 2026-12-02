use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Missing {
    installed: PathBuf,
    absent: PathBuf,
    envelope: PluginStateEnvelope,
}

pub(super) async fn add_unavailable_gain(
    doc: &Document,
    state: &mut Snapshot,
    dir: &Path,
) -> Missing {
    let mut slot = state
        .plugins
        .iter()
        .find(|p| p.slot.id == "gain")
        .unwrap()
        .slot
        .clone();
    let envelope = doc
        .plugin_state(slot.id.clone(), state.revision)
        .await
        .unwrap();
    slot.locator = installed(&slot).unwrap();
    let installed = PathBuf::from(&slot.locator.artifact_path);
    let absent = dir.join(installed.file_name().unwrap());
    slot.builtin = None;
    slot.locator.artifact_path = absent.to_str().unwrap().into();
    slot.channel = "audio-1".into();
    slot.id = "missing-gain".into();
    for (op, edit) in [
        ("add-unavailable", PluginEdit::Add(slot)),
        (
            "save-unavailable",
            PluginEdit::State {
                id: "missing-gain".into(),
                envelope: envelope.clone(),
            },
        ),
    ] {
        *state = doc
            .edit(Edit::Plugin(edit), state, op.into())
            .await
            .unwrap();
    }
    Missing {
        installed,
        absent,
        envelope,
    }
}

fn install_bundle(src: &Path, dst: &Path) {
    if src.is_file() {
        fs::copy(src, dst).unwrap();
    } else {
        fs::create_dir(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            install_bundle(&entry.path(), &dst.join(entry.file_name()));
        }
    }
}

impl Missing {
    pub(super) async fn verify_bypass_and_restore(
        &self,
        rack: &Rack,
        audio: &AudioSession,
        doc: &Document,
        state: &mut Snapshot,
    ) {
        let revision = state.revision;
        let before = state.plugins.clone();
        audio.transport("play").await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let ControlResult::MixerSnapshot { meters } =
                    audio.request(ControlCommand::MixerSnapshot).await.unwrap()
                else {
                    panic!("no mixer snapshot")
                };
                if meters
                    .iter()
                    .any(|m| m.channel_id == "output-1-2" && m.post_left > 0.001)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(8)).await;
            }
        })
        .await
        .expect("missing effect on another track silenced the instrument");
        audio.transport("stop").await.unwrap();
        rack.capture(audio, doc, state, "capture-missing".into())
            .await
            .unwrap();
        assert_eq!(state.revision, revision);
        assert_eq!(state.plugins, before);
        assert!(!state.dirty);
        assert_eq!(
            doc.plugin_state("missing-gain".into(), revision)
                .await
                .unwrap(),
            self.envelope
        );
        let offline = rack
            .prepare(audio, doc, state, 48_000, "unavailable-offline".into())
            .await;
        assert!(
            offline
                .err()
                .unwrap()
                .contains(self.absent.to_str().unwrap())
        );
        install_bundle(&self.installed, &self.absent);
        assert!(
            rack.deploy(audio, doc, state, "retry".into())
                .await
                .unwrap()
                .is_empty()
        );
        let handle = rack.active.borrow()["missing-gain"].handle.clone();
        let ControlResult::PluginParameters { parameters } = audio
            .request(ControlCommand::PluginParameters {
                instance_id: handle,
            })
            .await
            .unwrap()
        else {
            panic!("restored plug-in is inactive")
        };
        assert!(
            parameters
                .iter()
                .any(|p| p.title.eq_ignore_ascii_case("gain") && (p.value + 12.).abs() < 0.001)
        );
        assert_eq!(state.revision, revision);
    }
}
