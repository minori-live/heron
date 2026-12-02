use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, PluginAnalysisFailure, PluginAnalysisJobStatus,
    PluginAnalysisSettings, PluginLocator, PluginStateEnvelope,
};

use super::plot::Plots;
use crate::audio::AudioSession;

static NEXT_MEASUREMENT: AtomicU64 = AtomicU64::new(1);

pub enum Update {
    Progress(String, f64),
    Measured(Plots),
    Cancelled,
    Failed(String),
}

#[derive(Default, Clone)]
pub struct Chains {
    pub primary: Vec<PluginLocator>,
    pub comparison: Option<Vec<PluginLocator>>,
}

pub struct Measurement {
    pub updates: mpsc::Receiver<Update>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Measurement {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Measurement {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn start(
        audio: Arc<AudioSession>,
        chains: Chains,
        settings: PluginAnalysisSettings,
    ) -> Result<Self, String> {
        let id = format!(
            "nsh-{}-{}",
            audio.host.session_epoch(),
            NEXT_MEASUREMENT.fetch_add(1, Ordering::Relaxed)
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (output, updates) = mpsc::channel();
        thread::Builder::new()
            .name("heron-analysis-monitor".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .map_err(|err| err.to_string())
                    .and_then(|rt| {
                        rt.block_on(measure(&audio, &id, chains, settings, &flag, &output))
                    });
                let _ = output.send(result.unwrap_or_else(Update::Failed));
            })
            .map_err(|err| err.to_string())?;
        Ok(Self { cancel, updates })
    }
}

async fn job(
    audio: &AudioSession,
    command: ControlCommand,
) -> Result<PluginAnalysisJobStatus, String> {
    match audio.request(command).await? {
        ControlResult::PluginAnalysis {
            plugin_analysis_status,
        } => Ok(plugin_analysis_status),
        _ => Err("Unexpected analysis response".into()),
    }
}

async fn measure(
    audio: &AudioSession,
    id: &str,
    chains: Chains,
    settings: PluginAnalysisSettings,
    cancel: &AtomicBool,
    output: &mpsc::Sender<Update>,
) -> Result<Update, String> {
    let mut loaded = Vec::new();
    let mut command = async {
        let mut load = async |chain: Vec<PluginLocator>| -> Result<(Vec<String>, u32), String> {
            let mut instances = Vec::new();
            let mut latency = 0_u32;
            for locator in chain {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                let instance = format!("plugin-analysis-measure-{id}-{}", loaded.len());
                let (delay, _) = crate::plugin_instance::load(
                    audio,
                    &instance,
                    crate::plugin_instance::Load {
                        locator,
                        instrument: false,
                        state: PluginStateEnvelope {
                            version: 1,
                            chunks: vec![],
                        },
                        rate: settings.sample_rate,
                        ara_factory_class_id: None,
                        routing: &Default::default(),
                    },
                )
                .await?;
                loaded.push(instance.clone());
                instances.push(instance);
                latency = latency.checked_add(delay).ok_or("Chain latency overflow")?;
            }
            Ok((instances, latency))
        };
        let (primary, latency) = load(chains.primary).await?;
        let (comparison, delay) = match chains.comparison {
            Some(chain) => {
                let (ids, delay) = load(chain).await?;
                (Some(ids), delay)
            }
            None => (None, 0),
        };
        let start = ControlCommand::StartPluginAnalysis {
            operation_id: id.into(),
            instance_ids: primary,
            comparison_instance_ids: comparison,
            settings,
            reported_latency_samples: latency.max(delay),
        };
        run_job(audio, id, start, cancel, output).await
    }
    .await;
    for instance in loaded.into_iter().rev() {
        if let Err(err) = crate::plugin_instance::unload(audio, &instance).await {
            command = Err(err);
        }
    }
    command
}

async fn run_job(
    audio: &AudioSession,
    id: &str,
    start: ControlCommand,
    cancel: &AtomicBool,
    output: &mpsc::Sender<Update>,
) -> Result<Update, String> {
    if cancel.load(Ordering::Acquire) {
        return Ok(Update::Cancelled);
    }
    let mut status = job(audio, start).await?;
    if let PluginAnalysisJobStatus::Failed { failure } = status {
        return Err(format!("Measurement could not start: {failure:?}"));
    }
    let mut cancelling = false;
    let result = loop {
        match status {
            PluginAnalysisJobStatus::Running { phase, progress } => {
                let _ = output.send(Update::Progress(phase, progress));
                tokio::time::sleep(Duration::from_millis(100)).await;
                let command = if !cancelling && cancel.load(Ordering::Acquire) {
                    cancelling = true;
                    ControlCommand::CancelPluginAnalysis {
                        operation_id: id.into(),
                    }
                } else {
                    ControlCommand::PluginAnalysisStatus {
                        operation_id: id.into(),
                    }
                };
                match job(audio, command).await {
                    Ok(next) => status = next,
                    Err(err) => {
                        // A lost reply can leave a job in flight. Request cancellation
                        // before releasing its isolated processor.
                        status = job(
                            audio,
                            ControlCommand::CancelPluginAnalysis {
                                operation_id: id.into(),
                            },
                        )
                        .await
                        .map_err(|_| err)?;
                        cancelling = true;
                    }
                }
            }
            PluginAnalysisJobStatus::Completed { report } => {
                break Plots::from_report(report).map(Update::Measured);
            }
            PluginAnalysisJobStatus::Failed {
                failure: PluginAnalysisFailure::Cancelled,
            } => break Ok(Update::Cancelled),
            PluginAnalysisJobStatus::Failed { failure } => {
                break Err(format!("Measurement failed: {failure:?}"));
            }
        }
    };
    job(
        audio,
        ControlCommand::ReleasePluginAnalysis {
            operation_id: id.into(),
        },
    )
    .await?;
    result
}
