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
    PluginAnalysisSettings,
};

use super::{Slot, plot::Plots};
use crate::audio::AudioSession;

static NEXT_MEASUREMENT: AtomicU64 = AtomicU64::new(1);

pub enum Update {
    Progress(String, f64),
    Measured(Vec<Plots>),
    Cancelled,
    Failed(String),
}

#[derive(Default, Clone)]
pub struct Chains {
    pub primary: Vec<Slot>,
    pub comparison: Option<Vec<Slot>>,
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
    let mut groups = vec![(chains.primary.clone(), None)];
    if let Some(comparison) = chains.comparison {
        groups.push((comparison.clone(), None));
        groups.push((chains.primary, Some(comparison)));
    }
    let total = groups.len();
    let mut reports = Vec::with_capacity(total);
    for (index, (primary, comparison)) in groups.into_iter().enumerate() {
        let operation = format!("{id}-{index}");
        let mut loaded = Vec::new();
        let result = async {
            let mut load = async |chain: Vec<Slot>| -> Result<(Vec<String>, u32), String> {
                let mut instances = Vec::new();
                let mut latency = 0_u32;
                for slot in chain {
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let instance = format!("plugin-analysis-measure-{operation}-{}", loaded.len());
                    let delay = slot.load(audio, &instance, settings.sample_rate).await?;
                    loaded.push(instance.clone());
                    instances.push(instance);
                    latency = latency.checked_add(delay).ok_or("Chain latency overflow")?;
                }
                Ok((instances, latency))
            };
            let (primary, latency) = load(primary).await?;
            let (comparison, delay) = match comparison {
                Some(chain) => {
                    let (ids, delay) = load(chain).await?;
                    (Some(ids), delay)
                }
                None => (None, 0),
            };

            let start = ControlCommand::StartPluginAnalysis {
                operation_id: operation.clone(),
                instance_ids: primary,
                comparison_instance_ids: comparison,
                settings: settings.clone(),
                reported_latency_samples: latency.max(delay),
            };
            run_job(audio, &operation, start, cancel, output, (index, total)).await
        }
        .await;
        let mut release_error = None;
        for instance in loaded.into_iter().rev() {
            if let Err(e) = crate::plugin_instance::unload(audio, &instance).await {
                release_error = Some(e);
            }
        }
        if let Some(err) = release_error {
            return Err(err);
        }
        match result? {
            Some(report) => reports.push(report),
            None => return Ok(Update::Cancelled),
        }
    }
    Ok(Update::Measured(reports))
}

async fn run_job(
    audio: &AudioSession,
    id: &str,
    start: ControlCommand,
    cancel: &AtomicBool,
    output: &mpsc::Sender<Update>,
    group: (usize, usize),
) -> Result<Option<Plots>, String> {
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut status = job(audio, start).await?;
    if let PluginAnalysisJobStatus::Failed { failure } = status {
        return Err(format!("Measurement could not start: {failure:?}"));
    }
    let mut cancelling = false;
    let result = loop {
        match status {
            PluginAnalysisJobStatus::Running { phase, progress } => {
                let _ = output.send(Update::Progress(
                    phase,
                    (group.0 as f64 + progress) / group.1 as f64,
                ));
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
                break Plots::from_report(report).map(Some);
            }
            PluginAnalysisJobStatus::Failed {
                failure: PluginAnalysisFailure::Cancelled,
            } => break Ok(None),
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
