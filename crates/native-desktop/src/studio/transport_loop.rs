use super::{Session, timeline};
use heron_dsp_runtime::{
    protocol::{ControlCommand, TransportControl},
    tempo::TempoMap,
};
use std::rc::Rc;

impl Session {
    pub(super) fn toggle_cycle(self: &Rc<Self>) {
        let range = if self.cycle_defined.get() {
            self.loop_range.get_untracked()
        } else {
            let Some(state) = self.state.get_untracked() else {
                return;
            };
            let Ok(map) = TempoMap::new(
                state.musical.tempo_events,
                state.musical.time_signature_events,
            ) else {
                return;
            };
            let head = timeline::musical_playhead(self, &map).unwrap_or(0);
            let Some(m) = map
                .time_signature_events()
                .iter()
                .rev()
                .find(|m| m.tick <= head)
            else {
                return;
            };
            let length = u64::from(heron_dsp_runtime::MUSICAL_TICKS_PER_QUARTER)
                * 4
                * u64::from(m.numerator)
                / u64::from(m.denominator);
            let left = m.tick + (head - m.tick) / length * length;
            (left, left + length)
        };
        self.set_loop_range(range.0, range.1, !self.cycle.get_untracked());
    }
    pub(super) fn set_loop_range(self: &Rc<Self>, start: u64, end: u64, enabled: bool) {
        if start >= end || end > i64::MAX as u64 {
            return;
        }
        self.pending_cycle.set(Some((start, end, enabled)));
        if self.audio.host.telemetry().sample_rate == 0 {
            self.loop_range.set((start, end));
            self.cycle.set(enabled);
            self.cycle_defined.set(true);
            return;
        }
        let s = self.clone();
        self.tasks.spawn(async move {
            if let Err(e) = s.apply_pending_cycle().await {
                s.status.set(e);
            }
        });
    }
    pub(super) async fn apply_pending_cycle(&self) -> Result<(), String> {
        let Some((start, end, enabled)) = self.pending_cycle.get() else {
            return Ok(());
        };
        self.audio
            .request(ControlCommand::Transport {
                command: TransportControl {
                    kind: "set-loop".into(),
                    position_frames: None,
                    loop_enabled: Some(enabled),
                    loop_start_tick: Some(start as i64),
                    loop_end_tick: Some(end as i64),
                },
            })
            .await?;
        if self.pending_cycle.get() == Some((start, end, enabled)) {
            self.pending_cycle.set(None);
            self.loop_range.set((start, end));
            self.cycle.set(enabled);
            self.cycle_defined.set(true);
        }
        Ok(())
    }
}
