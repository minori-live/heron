use crate::audio::AudioSession;
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, PluginLocator, PluginStateEnvelope,
};
#[derive(Clone, PartialEq)]
pub struct Choice {
    pub name: String,
    pub instrument: bool,
    pub locator: PluginLocator,
    pub builtin: Option<String>,
    pub ara_factory_class_id: Option<String>,
}

pub async fn bundled() -> Result<Vec<Choice>, String> {
    let entries = nsh_core::prelude::blocking(crate::builtin::inventory)
        .await
        .map_err(|e| e.to_string())??;
    Ok(entries
        .into_iter()
        .map(|e| Choice {
            instrument: e.instrument(),
            locator: e.portable_locator(),
            name: e.name,
            builtin: Some(e.builtin_id),
            ara_factory_class_id: None,
        })
        .collect())
}

pub async fn pick() -> Result<Option<(std::path::PathBuf, Vec<crate::editor::Class>)>, String> {
    use nsh_core::{
        file_dialog::OpenDialog,
        prelude::{blocking, pick_paths},
    };
    let Some(path) = pick_paths(
        OpenDialog::files_and_folders().title(crate::i18n::message("Add a VST3 or CLAP plug-in")),
    )
    .await?
    .and_then(|v| v.into_iter().next()) else {
        return Ok(None);
    };
    let file = path.clone();
    let classes = blocking(move || crate::editor::probe(&file))
        .await
        .map_err(|e| e.to_string())??;
    Ok(Some((path, classes)))
}

pub async fn choices() -> Result<Option<Vec<Choice>>, String> {
    let Some((path, classes)) = pick().await? else {
        return Ok(None);
    };
    let format = crate::editor::format(&path)?;
    let path = path.to_str().ok_or("Invalid plug-in path")?;
    Ok(Some(
        classes
            .into_iter()
            .map(|class| Choice {
                name: class.name,
                instrument: class
                    .categories
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case("instrument")),
                locator: PluginLocator {
                    format,
                    artifact_path: path.into(),
                    native_id: class.class_id,
                },
                builtin: None,
                ara_factory_class_id: class.ara.map(|a| a.factory_class_id),
            })
            .collect(),
    ))
}

pub async fn load(
    audio: &AudioSession,
    id: &str,
    locator: PluginLocator,
    instrument: bool,
    state: PluginStateEnvelope,
    rate: u32,
    ara_factory_class_id: Option<String>,
) -> Result<(u32, Option<u32>), String> {
    match audio
        .request(ControlCommand::LoadPlugin {
            instance_id: id.into(),
            locator,
            plugin_kind: if instrument { "instrument" } else { "effect" }.into(),
            audio_mode: Default::default(),
            active_aux_inputs: vec![],
            sample_rate: rate.into(),
            state,
            ara_factory_class_id,
        })
        .await?
    {
        ControlResult::PluginLoaded {
            latency_samples,
            tail_samples,
            ..
        } => Ok((latency_samples, tail_samples)),
        _ => Err("Plug-in did not confirm load".into()),
    }
}
pub async fn state(audio: &AudioSession, id: &str) -> Result<PluginStateEnvelope, String> {
    match audio
        .request(ControlCommand::SavePluginState {
            instance_id: id.into(),
        })
        .await?
    {
        ControlResult::PluginState { state } => Ok(state),
        _ => Err("Could not capture native plug-in state".into()),
    }
}
pub async fn unload(audio: &AudioSession, id: &str) -> Result<(), String> {
    match audio
        .request(ControlCommand::UnloadPlugin {
            instance_id: id.into(),
        })
        .await?
    {
        ControlResult::Accepted => Ok(()),
        _ => Err("Plug-in did not confirm release".into()),
    }
}
