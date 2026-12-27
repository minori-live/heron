//! Edit owns a silent plug-in instance. Perform borrows the current graph's
//! instance and records only volatile observations for the Capture dialog.
use super::{Session, runtime};
use crate::plugin_instance;
use heron_dsp_runtime::protocol::PluginStateEnvelope;
use heron_project_document::{
    live::{Field, FieldValue, LiveActivation, LiveEdit},
    studio_plugins::state_digest,
};
use nsh_core::prelude::{effect, timer};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Duration};

pub(super) struct Lease {
    slot: String,
    instance: String,
    running: bool,
    baseline: RefCell<Baseline>,
}

struct Baseline {
    state: [u8; 32],
    parameters: BTreeMap<String, f64>,
}

impl Baseline {
    async fn read(
        s: &Session,
        rig: &LiveActivation,
        slot: &str,
        instance: &str,
    ) -> Result<(Self, PluginStateEnvelope), String> {
        let mut state = plugin_instance::state(&s.audio, instance).await?;
        state.chunks.sort_by(|a, b| a.key.cmp(&b.key));
        let digest = state_digest(&state).map_err(|e| e.to_string())?;
        // Explicit parameter fields replay after the opaque state. Compare the
        // plug-in's actual readback (including quantization) only for those keys.
        let mut parameters = BTreeMap::new();
        let keys = rig
            .fields
            .keys()
            .filter_map(|f| match f {
                Field::PluginParameter { id, key } if id == slot => Some(key.as_str()),
                _ => None,
            })
            .collect::<std::collections::BTreeSet<_>>();
        if !keys.is_empty() {
            for p in plugin_instance::controllable_parameters(&s.audio, instance).await? {
                if keys.contains(p.parameter_key.as_str()) {
                    parameters.insert(p.parameter_key, p.value);
                }
            }
        }
        Ok((
            Self {
                state: digest,
                parameters,
            },
            state,
        ))
    }

    fn changes(
        &self,
        slot: &str,
        next: &Self,
        state: PluginStateEnvelope,
    ) -> Vec<(Field, FieldValue)> {
        let mut changes = Vec::new();
        if self.state != next.state {
            changes.push((
                Field::PluginState { id: slot.into() },
                FieldValue::State(state),
            ));
        }
        for (key, value) in &next.parameters {
            if self.parameters.get(key).is_some_and(|old| old != value) {
                changes.push((
                    Field::PluginParameter {
                        id: slot.into(),
                        key: key.clone(),
                    },
                    FieldValue::Scalar(*value),
                ));
            }
        }
        changes
    }
}

// Closing a standalone window and opening an Analysis editor can both end
// this lease. A late notification must never close a newly opened instance.
pub(super) fn watch_close(s: &Rc<Session>) {
    let weak = Rc::downgrade(s);
    effect(move || {
        let Some(s) = weak.upgrade() else { return };
        let active = s.editor.active_instance();
        let Some(lease) = s.editing.borrow().clone() else {
            return;
        };
        if active.as_ref() == Some(&lease.instance) {
            return;
        }
        s.tasks.spawn(async move {
            while s.busy.get_untracked() {
                timer(Duration::from_millis(20)).await;
            }
            if s.editing
                .borrow()
                .as_ref()
                .is_some_and(|l| Rc::ptr_eq(l, &lease))
                && s.editor.project_instance().as_ref() != Some(&lease.instance)
            {
                s.run(|s| async move { s.finish_editor().await });
            }
        });
    });
}

impl Session {
    pub(super) fn editing_slot(&self, id: &str) -> bool {
        self.editing
            .borrow()
            .as_ref()
            .is_some_and(|l| !l.running && l.slot == id)
    }

    pub(super) fn replaces_editor(&self, edits: &[LiveEdit]) -> bool {
        edits.iter().any(|edit| match edit {
            LiveEdit::RemovePlugin { id }
            | LiveEdit::ConfigurePlugin { id, .. }
            | LiveEdit::SetField {
                field: Field::PluginState { id } | Field::PluginParameter { id, .. },
                ..
            } => self.editing_slot(id),
            _ => false,
        })
    }

    pub(super) fn open_editor(self: &Rc<Self>, slot: String) {
        self.run(move |s| async move {
            let title = s
                .state
                .with_untracked(|state| {
                    let rig = &state.as_ref()?.rig;
                    let p = rig.plugins.iter().find(|p| p.id == slot)?;
                    Some(format!(
                        "{} — {}",
                        super::labels::channel(rig, &p.channel),
                        super::slots::name(p)
                    ))
                })
                .ok_or("Missing plug-in slot")?;
            let current = s.editing.borrow().clone();
            if let Some(lease) = current
                && lease.slot == slot
                && s.editor.project_instance().as_ref() == Some(&lease.instance)
            {
                return s.editor.open_existing(lease.instance.clone(), title).await;
            }
            s.finish_editor().await?;
            let state = s.current()?;
            let rig = &state.rig;
            let p = rig
                .plugins
                .iter()
                .find(|p| p.id == slot)
                .ok_or("Missing plug-in slot")?;
            let instance = if state.running {
                s.active_ids
                    .borrow()
                    .get(&slot)
                    .cloned()
                    .ok_or("Plug-in is inactive")?
            } else {
                let id = s.operation();
                runtime::load_slot(&s.audio, rig, p, &id, rig.config.sample_rate).await?;
                id
            };
            let result = async {
                if !state.running {
                    runtime::apply_parameters(&s.audio, rig, &slot, &instance).await?;
                }
                let (baseline, _) = Baseline::read(&s, rig, &slot, &instance).await?;
                s.editor.open_existing(instance.clone(), title).await?;
                Ok::<_, String>(baseline)
            }
            .await;
            match result {
                Ok(baseline) => {
                    s.editing.replace(Some(Rc::new(Lease {
                        slot,
                        instance,
                        running: state.running,
                        baseline: RefCell::new(baseline),
                    })));
                    Ok(())
                }
                Err(error) => {
                    if !state.running {
                        s.retired.borrow_mut().insert(instance.clone(), instance);
                        s.cleanup().await?;
                    }
                    Err(error)
                }
            }
        });
    }

    // Manual Save in Perform deliberately skips the volatile instance.
    pub(super) async fn capture_edit(&self) -> Result<(), String> {
        if self
            .editing
            .borrow()
            .as_ref()
            .is_some_and(|lease| !lease.running)
        {
            self.capture_editor().await?;
        }
        Ok(())
    }

    pub(super) async fn capture_editor(&self) -> Result<(), String> {
        let Some(lease) = self.editing.borrow().clone() else {
            return Ok(());
        };
        let state = self.current()?;
        if lease.running != state.running
            || lease.running && self.active_ids.borrow().get(&lease.slot) != Some(&lease.instance)
        {
            return Err("Plug-in is inactive".into());
        }
        let (next, state_bytes) =
            Baseline::read(self, &state.rig, &lease.slot, &lease.instance).await?;
        let changes = lease
            .baseline
            .borrow()
            .changes(&lease.slot, &next, state_bytes);
        if changes.is_empty() {
            return Ok(());
        }
        let operation = self.operation();
        let worker = self.worker()?;
        worker
            .with(move |d| {
                if state.running {
                    for (field, value) in changes {
                        d.observe(field, value)?;
                    }
                    Ok(())
                } else {
                    let edits = changes
                        .into_iter()
                        .map(|(field, value)| LiveEdit::SetField {
                            layer: state
                                .rig
                                .fields
                                .get(&field)
                                .map_or("project", |f| &f.owner)
                                .to_owned(),
                            field,
                            value: Some(value),
                        })
                        .collect::<Vec<_>>();
                    d.edit(state.rig.revision, &operation, &edits)
                }
            })
            .await?;
        lease.baseline.replace(next);
        self.parameters.set(None);
        self.state.set(Some(worker.with(|d| d.state()).await?));
        Ok(())
    }

    pub(super) async fn finish_editor(&self) -> Result<(), String> {
        let Some(lease) = self.editing.borrow().clone() else {
            return Ok(());
        };
        if self.editor.project_instance().as_ref() == Some(&lease.instance) {
            self.editor.release().await?;
        }
        // A failed state read or document commit keeps the instance available
        // for a retry. Borrowed graph instances retire only with their graph.
        self.capture_editor().await?;
        self.editing.take();
        if !lease.running {
            self.retired
                .borrow_mut()
                .insert(lease.instance.clone(), lease.instance.clone());
            self.cleanup().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
