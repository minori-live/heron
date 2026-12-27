use crate::audio::AudioSession;
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, PluginLocator, PluginParameter, PluginStateEnvelope,
};

pub async fn controllable_parameters(
    audio: &AudioSession,
    instance: &str,
) -> Result<Vec<PluginParameter>, String> {
    match audio
        .request(ControlCommand::PluginParameters {
            instance_id: instance.into(),
        })
        .await?
    {
        ControlResult::PluginParameters { parameters } => Ok(parameters
            .into_iter()
            .filter(|p| !p.hidden && !p.read_only && p.automatable)
            .collect()),
        _ => Err("The plug-in did not return its parameters".into()),
    }
}
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Choice {
    pub name: String,
    pub vendor: String,
    pub categories: Vec<String>,
    pub modes: Vec<heron_dsp_runtime::protocol::PluginAudioMode>,
    pub instrument: bool,
    pub locator: PluginLocator,
    pub builtin: Option<String>,
    pub ara_factory_class_id: Option<String>,
    pub audio: heron_project_document::plugin_audio::PluginAudio,
}

impl Choice {
    pub fn into_slot(
        self,
        id: String,
        channel: String,
        index: u32,
    ) -> heron_project_document::studio_plugins::PluginSlot {
        heron_project_document::studio_plugins::PluginSlot {
            id,
            channel,
            slot: index,
            instrument: self.instrument,
            name: self.name,
            locator: self.locator,
            builtin: self.builtin,
            ara_factory_class_id: self.ara_factory_class_id,
            audio: self.audio,
        }
    }
}

pub async fn bundled() -> Result<Vec<Choice>, String> {
    let external = crate::app::catalog::cached();
    let entries = match nsh_core::prelude::blocking(builtins)
        .await
        .map_err(|e| e.to_string())?
    {
        Ok(entries) => entries,
        Err(error) if external.is_empty() => return Err(error),
        Err(error) => {
            eprintln!("Built-in plug-in inventory: {error}");
            return Ok(external);
        }
    };
    Ok(entries.into_iter().chain(external).collect())
}

pub(crate) fn builtins() -> Result<Vec<Choice>, String> {
    Ok(crate::builtin::inventory()?
        .into_iter()
        .map(|e| Choice {
            instrument: e.instrument(),
            locator: e.portable_locator(),
            name: e.name,
            vendor: "Heron Studio".into(),
            categories: Vec::new(),
            modes: Vec::new(),
            builtin: Some(e.builtin_id),
            ara_factory_class_id: None,
            audio: Default::default(),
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
    let classes = blocking(move || crate::editor::probe_layouts(&file))
        .await
        .map_err(|e| e.to_string())??;
    Ok(Some((path, classes)))
}

pub async fn choices() -> Result<Option<Vec<Choice>>, String> {
    let Some((path, classes)) = pick().await? else {
        return Ok(None);
    };
    from_classes(&path, classes).map(Some)
}
pub(crate) fn from_classes(
    path: &std::path::Path,
    classes: Vec<crate::editor::Class>,
) -> Result<Vec<Choice>, String> {
    let format = crate::editor::format(path)?;
    let path = path.to_str().ok_or("Invalid plug-in path")?;
    Ok(classes
        .into_iter()
        .filter(|c| !c.supported_audio_modes.is_empty())
        .map(|class| Choice {
            audio: crate::plugin_routing::preferred(&class),
            name: class.name,
            instrument: class
                .categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case("instrument")),
            vendor: class.vendor,
            categories: class.categories,
            modes: class.supported_audio_modes,
            locator: PluginLocator {
                format,
                artifact_path: path.into(),
                native_id: class.class_id,
            },
            builtin: None,
            ara_factory_class_id: class.ara.map(|a| a.factory_class_id),
        })
        .collect())
}

pub struct Load<'a> {
    pub locator: PluginLocator,
    pub instrument: bool,
    pub state: PluginStateEnvelope,
    pub rate: u32,
    pub ara_factory_class_id: Option<String>,
    pub routing: &'a heron_project_document::plugin_audio::PluginAudio,
}
pub async fn load(
    audio: &AudioSession,
    id: &str,
    spec: Load<'_>,
) -> Result<(u32, Option<u32>), String> {
    let Load {
        locator,
        instrument,
        state,
        rate,
        ara_factory_class_id,
        routing,
    } = spec;
    match audio
        .request(ControlCommand::LoadPlugin {
            instance_id: id.into(),
            locator,
            plugin_kind: if instrument { "instrument" } else { "effect" }.into(),
            audio_mode: routing.processor_mode(),
            active_aux_inputs: routing.active_inputs(),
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
