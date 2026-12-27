use super::*;
use crate::{
    analysis::task::{Chains, Measurement, Update},
    audio::AudioSession,
};
use heron_dsp_runtime::protocol::{PluginAnalysisSettings, PluginLocator};
use std::{
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

fn await_measurement(session: &AudioSession, run: &Measurement, cancel: bool) -> Update {
    let start = Instant::now();
    loop {
        session.host.drain_ui_work().unwrap();
        match run.updates.try_recv() {
            Ok(Update::Progress(..)) if cancel => run.cancel(),
            Ok(Update::Progress(..)) | Err(TryRecvError::Empty) => {}
            Ok(update) => return update,
            Err(e) => panic!("analysis worker stopped: {e}"),
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "analysis worker timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn verify_sweeps(plugin: Option<PluginLocator>) {
    let _device = crate::audio::TEST_DEVICE.blocking_lock();
    let session = AudioSession::start().unwrap();
    let settings = PluginAnalysisSettings {
        ramp_start_dbfs: -30.,
        ramp_end_dbfs: -18.,
        ramp_step_db: 12.,
        ..Default::default()
    };
    let chains = Chains {
        primary: plugin
            .into_iter()
            .map(|locator| {
                crate::analysis::Slot::new(crate::plugin_instance::Choice {
                    name: "Unity".into(),
                    vendor: String::new(),
                    categories: vec![],
                    modes: vec![],
                    instrument: false,
                    locator,
                    builtin: None,
                    ara_factory_class_id: None,
                    audio: Default::default(),
                })
            })
            .collect(),
        comparison: None,
    };
    let run = Measurement::start(session.clone(), chains.clone(), settings.clone()).unwrap();
    assert!(matches!(
        await_measurement(&session, &run, true),
        Update::Cancelled
    ));
    let run = Measurement::start(session.clone(), chains, settings).unwrap();
    let plots = match await_measurement(&session, &run, false) {
        Update::Measured(mut reports) => {
            assert_eq!(reports.len(), 1);
            reports.pop().unwrap()
        }
        Update::Failed(err) => panic!("measurement failed: {err}"),
        _ => panic!("expected completed measurement"),
    };
    session.host.close();
    assert_eq!(plots.maps.len(), 4);
    for channel in 0..2 {
        let linear = plots
            .maps
            .iter()
            .find(|m| m.channel == channel && !m.logarithmic)
            .unwrap();
        // The measured ridge of the linear sweep moves from ~5 to ~15 kHz.
        for (column, frequency) in [(COLS / 4, 5000.), (COLS * 3 / 4, 15000.)] {
            let bins = &linear.levels[column * ROWS..(column + 1) * ROWS];
            let (peak, &level) = bins
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.total_cmp(b))
                .unwrap();
            let actual = peak as f64 * linear.max_hz / ROWS as f64;
            assert!(
                (actual - frequency).abs() < 1000. && level > -50.,
                "{actual} Hz, {level} dBFS"
            );
        }
        assert!(
            plots
                .curves
                .iter()
                .any(|c| c.input == channel && c.output == channel && c.db.len() >= 64)
        );
    }
}

#[test]
fn cancelled_measurement_restarts_and_displays_measured_sweep_bins() {
    verify_sweeps(None);
}

#[test]
#[ignore = "requires an installed unity gain VST3 or CLAP effect"]
fn native_effect_measurement() {
    let path = std::path::PathBuf::from(std::env::var_os("HERON_ANALYSIS_TEST_PLUGIN").unwrap());
    let plugin = PluginLocator {
        format: crate::editor::format(&path).unwrap(),
        artifact_path: path.to_str().unwrap().into(),
        native_id: std::env::var("HERON_ANALYSIS_TEST_CLASS").unwrap(),
    };
    verify_sweeps(Some(plugin));
}
