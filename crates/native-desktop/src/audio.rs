use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use heron_audio_host::runtime::embedded::{EmbeddedAudioHost, EmbeddedMeter, EmbeddedRuntimeError};
use heron_dsp_runtime::protocol::{
    ControlCommand, ControlRequest, ControlResult, TransportControl,
};
use nsh_core::prelude::{Signal, run_on_main_thread, spawn, timer};
use tokio::sync::Notify;

pub struct AudioSession {
    pub(crate) midi_config:
        tokio::sync::Mutex<Option<heron_dsp_runtime::protocol::MidiSyncPreferences>>,
    pub host: EmbeddedAudioHost,
    wake: Arc<Notify>,
    next_request: AtomicU64,
    pub(crate) transport_revision: AtomicU64,
    pub(crate) recovering_device: AtomicBool,
}

// Each native process owns one duplex device and its realtime ring readers.
#[cfg(test)]
pub static TEST_DEVICE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl AudioSession {
    /// Platform main thread. Native editors are initialized and drained on this same thread.
    pub fn start() -> Result<Arc<Self>, EmbeddedRuntimeError> {
        let wake = Arc::new(Notify::new());
        let ui_wake = Arc::clone(&wake);
        let host = EmbeddedAudioHost::start(
            crate::preferences::options::Options::read()
                .unwrap_or_default()
                .runtime(),
            None,
            Some(Arc::new(move || ui_wake.notify_one())),
        )?;
        Ok(Arc::new(Self {
            midi_config: Default::default(),
            host,
            wake,
            next_request: AtomicU64::new(1),
            transport_revision: AtomicU64::new(0),
            recovering_device: AtomicBool::new(false),
        }))
    }

    pub async fn request(&self, command: ControlCommand) -> Result<ControlResult, String> {
        if self.recovering_device.load(Ordering::Acquire)
            && matches!(
                command,
                ControlCommand::StartAudioEngine { .. }
                    | ControlCommand::StartRecording { .. }
                    | ControlCommand::StartMidiRecording { .. }
            )
        {
            return Err(crate::i18n::message("Complete audio device recovery first"));
        }
        if matches!(command, ControlCommand::Transport { .. }) {
            self.transport_revision.fetch_add(1, Ordering::Relaxed);
        }
        let request_id = self.next_request.fetch_add(1, Ordering::Relaxed);
        let reply = self
            .host
            .request(ControlRequest {
                request_id,
                command,
            })
            .await
            .map_err(|error| error.to_string())?;
        match reply.result {
            ControlResult::Error { error } => {
                Err(format!("{:?} ({})", error.code, error.correlation_id))
            }
            ControlResult::Busy => Err("The audio engine is busy".into()),
            value => Ok(value),
        }
    }

    pub async fn transport(&self, kind: &str) -> Result<String, String> {
        self.position_transport(kind, None).await
    }

    pub async fn position_transport(
        &self,
        kind: &str,
        position_frames: Option<i64>,
    ) -> Result<String, String> {
        let reply = self
            .request(ControlCommand::Transport {
                command: TransportControl {
                    kind: kind.to_owned(),
                    position_frames,
                    loop_enabled: None,
                    loop_start_tick: None,
                    loop_end_tick: None,
                },
            })
            .await?;
        match reply {
            ControlResult::TransportSnapshot { transport } => Ok(transport.state),
            ControlResult::Accepted => Ok(String::new()),
            _ => Err("Unexpected transport response".into()),
        }
    }

    pub fn drive(
        self: &Arc<Self>,
        clock: Signal<String>,
        meters: Signal<Vec<EmbeddedMeter>>,
        transport: Signal<u32>,
    ) {
        let session = Arc::clone(self);
        spawn(async move {
            loop {
                // One outstanding main-thread task. Timers also serve idle CLAP/ARA plug-ins.
                tokio::select! {
                    () = session.wake.notified() => {},
                    () = timer(Duration::from_millis(16)) => {},
                }
                let dispatch = Arc::clone(&session);
                match run_on_main_thread(move || dispatch.host.drain_ui_work()).await {
                    Ok(Ok(true)) => session.wake.notify_one(),
                    Ok(Ok(false)) => {}
                    _ => break,
                }
            }
        });
        let session = Arc::clone(self);
        spawn(async move {
            loop {
                let frame = session.host.telemetry();
                if transport.get_untracked() != frame.transport_state {
                    transport.set(frame.transport_state);
                }
                if meters.with_untracked(|previous| previous != &frame.meters) {
                    meters.set(frame.meters);
                }
                let rate = u64::from(frame.sample_rate.max(1));
                let seconds = frame.position_frames / rate;
                let label = format!(
                    "{:02}:{:02}.{:03}",
                    seconds / 60,
                    seconds % 60,
                    (frame.position_frames % rate) * 1000 / rate
                );
                if clock.get_untracked() != label {
                    clock.set(label);
                }
                timer(Duration::from_millis(33)).await;
            }
        });
    }
}
