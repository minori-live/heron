use super::{Field, FieldValue, LiveDocument, LiveEdit, repository};
use crate::{DocumentError, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Preview values and destinations belong to one acknowledged activation and one
/// document revision. The host can render these entries as selectable fields.
pub struct CapturePreview {
    identity: Arc<()>,
    generation: u64,
    epoch: u64,
    serial: u64,
    revision: i64,
    entries: BTreeMap<Field, (u64, FieldValue, String)>,
}

impl CapturePreview {
    pub fn fields(&self) -> impl Iterator<Item = (&Field, &FieldValue, &str)> {
        self.entries
            .iter()
            .map(|(field, (_, value, owner))| (field, value, owner.as_str()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureSelection {
    pub field: Field,
    pub destination: String,
}

/// Volatile performance state never enters a manual save. The audio host owns
/// graph preparation and confirms a generation before creating this object.
pub struct LivePerformance {
    identity: Arc<()>,
    layer: String,
    generation: u64,
    epoch: u64,
    serial: u64,
    changes: BTreeMap<Field, (u64, FieldValue, bool)>,
    last_capture: Option<(String, u64, u64, Vec<CaptureSelection>, i64)>,
}

impl LiveDocument {
    pub fn acknowledge_activation(
        &mut self,
        layer: &str,
        generation: u64,
        expected: i64,
    ) -> Result<LivePerformance> {
        if self.active_generation.is_some()
            || generation <= self.last_generation
            || self.revision()? != expected
        {
            return Err(DocumentError::Conflict);
        }
        let hierarchy = repository::lineage(&self.working.db().read_transaction()?, layer)?;
        if hierarchy.len() == 2 {
            return Err(DocumentError::InvalidCommand);
        }
        self.active_generation = Some(generation);
        self.last_generation = generation;
        Ok(LivePerformance {
            identity: self.identity.clone(),
            layer: layer.into(),
            generation,
            epoch: 0,
            serial: 0,
            changes: BTreeMap::new(),
            last_capture: None,
        })
    }
}

impl LivePerformance {
    fn validate(&self, doc: &LiveDocument, generation: u64) -> Result<()> {
        if generation != self.generation
            || doc.active_generation != Some(generation)
            || !Arc::ptr_eq(&doc.identity, &self.identity)
        {
            Err(DocumentError::Conflict)
        } else {
            Ok(())
        }
    }

    /// Records an acknowledged runtime edit. A stale native callback cannot
    /// modify a new activation after a patch switch.
    pub fn observe(
        &mut self,
        doc: &LiveDocument,
        generation: u64,
        field: Field,
        value: FieldValue,
    ) -> Result<()> {
        self.validate(doc, generation)?;
        field.validate(&value)?;
        let baseline = doc.resolve(&self.layer, &field)?;
        self.serial = self
            .serial
            .checked_add(1)
            .ok_or(DocumentError::InvalidCommand)?;
        let dirty = baseline.as_ref().is_none_or(|v| v.value != value);
        self.changes.insert(field, (self.serial, value, dirty));
        Ok(())
    }

    pub fn preview(&self, doc: &LiveDocument) -> Result<CapturePreview> {
        self.validate(doc, self.generation)?;
        let mut entries = BTreeMap::new();
        for (field, (serial, value, dirty)) in &self.changes {
            if !dirty {
                continue;
            }
            let owner = doc
                .resolve(&self.layer, field)?
                .map(|r| r.owner)
                .unwrap_or_else(|| "project".into());
            entries.insert(field.clone(), (*serial, value.clone(), owner));
        }
        Ok(CapturePreview {
            identity: self.identity.clone(),
            generation: self.generation,
            epoch: self.epoch,
            serial: self.serial,
            revision: doc.revision()?,
            entries,
        })
    }

    pub fn capture(
        &mut self,
        doc: &mut LiveDocument,
        preview: &CapturePreview,
        selection: &[CaptureSelection],
        op: &str,
    ) -> Result<i64> {
        self.validate(doc, preview.generation)?;
        if !Arc::ptr_eq(&preview.identity, &self.identity) {
            return Err(DocumentError::Conflict);
        }
        if let Some((operation, epoch, serial, chosen, revision)) = &self.last_capture
            && operation == op
        {
            return if *epoch == preview.epoch && *serial == preview.serial && chosen == selection {
                Ok(*revision)
            } else {
                Err(DocumentError::OperationMismatch)
            };
        }
        if preview.epoch != self.epoch || preview.revision != doc.revision()? {
            return Err(DocumentError::Conflict);
        }
        let mut seen = BTreeSet::new();
        let mut edits = Vec::new();
        for item in selection {
            let (_, value, owner) = preview
                .entries
                .get(&item.field)
                .ok_or(DocumentError::InvalidCommand)?;
            if !seen.insert(&item.field)
                || (item.destination != *owner
                    && !(matches!(item.field, Field::PluginState { .. })
                        && item.destination == self.layer))
            {
                return Err(DocumentError::InvalidCommand);
            }
            edits.push(LiveEdit::SetField {
                layer: item.destination.clone(),
                field: item.field.clone(),
                value: Some(value.clone()),
            });
        }
        let next_epoch = self
            .epoch
            .checked_add(1)
            .ok_or(DocumentError::InvalidCommand)?;
        let revision = doc.apply(preview.revision, op, &edits)?;
        for item in selection {
            let (_, captured, _) = &preview.entries[&item.field];
            if let Some((_, current, dirty)) = self.changes.get_mut(&item.field) {
                *dirty = current != captured;
            }
        }
        self.changes.retain(|_, (_, _, dirty)| *dirty);
        self.last_capture = Some((
            op.into(),
            self.epoch,
            preview.serial,
            selection.to_owned(),
            revision,
        ));
        self.epoch = next_epoch;
        Ok(revision)
    }

    pub fn change_count(&self) -> usize {
        self.changes.values().filter(|(_, _, dirty)| *dirty).count()
    }
    pub fn has_changes(&self) -> bool {
        self.changes.values().any(|(_, _, dirty)| *dirty)
    }

    /// Call after the host has confirmed shutdown. Explicit discard is required
    /// for pending volatile edits when leaving Perform or changing patches.
    pub fn acknowledge_stop(
        &mut self,
        doc: &mut LiveDocument,
        generation: u64,
        discard: bool,
    ) -> Result<()> {
        self.validate(doc, generation)?;
        if self.has_changes() && !discard {
            return Err(DocumentError::InvalidCommand);
        }
        self.changes.clear();
        doc.active_generation = None;
        Ok(())
    }
}
