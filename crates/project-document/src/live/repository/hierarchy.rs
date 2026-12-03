use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Change = (Mutation, Mutation);

fn named_layer<'a>(layers: &'a [LiveLayer], id: &str) -> Result<&'a LiveLayer> {
    layers
        .iter()
        .find(|l| l.id == id && l.id != "project")
        .ok_or(DocumentError::InvalidCommand)
}

pub(super) fn local_fields(tx: &Tx<'_>, id: &str) -> Result<Vec<(Field, Stored)>> {
    let rows = query(
        tx.connection(),
        "SELECT target,scalar,state_oid FROM live_field WHERE layer=?1",
        [text(id)],
    )?;
    rows.iter()
        .map(|row| {
            let target =
                rmp_serde::from_slice(row[0].to_blob().ok_or(DocumentError::InvalidDocument)?)
                    .map_err(|_| DocumentError::InvalidDocument)?;
            let value = match (&row[1], &row[2]) {
                (n, Value::Null) if matches!(n, Value::Numeric(_)) => Stored::Scalar(n.as_float()),
                (Value::Null, oid) => {
                    Stored::State(oid.as_int().ok_or(DocumentError::InvalidDocument)?)
                }
                _ => return Err(DocumentError::InvalidDocument),
            };
            Ok((target, value))
        })
        .collect()
}

fn field_change(layer: &str, field: Field, value: Stored) -> Change {
    let set = |value| Mutation::Field {
        layer: layer.into(),
        field: field.clone(),
        value,
    };
    (set(Some(value)), set(None))
}

fn copy_one(
    tx: &Tx<'_>,
    changes: &mut Vec<Change>,
    layer: &LiveLayer,
    id: &str,
    parent: &str,
    name: &str,
) -> Result<()> {
    changes.push((
        Mutation::Layer {
            id: id.into(),
            parent: parent.into(),
            name: name.into(),
            kind: layer.kind.clone(),
        },
        Mutation::RemoveLayer(id.into()),
    ));
    for (field, value) in local_fields(tx, &layer.id)? {
        changes.push(field_change(id, field, value));
    }
    Ok(())
}

fn delete_one(tx: &Tx<'_>, changes: &mut Vec<Change>, layer: &LiveLayer) -> Result<()> {
    for (field, value) in local_fields(tx, &layer.id)? {
        let (set, clear) = field_change(&layer.id, field, value);
        changes.push((clear, set));
    }
    let position = only_number(&query(
        tx.connection(),
        "SELECT rowid FROM live_layer WHERE id=?1",
        [text(&layer.id)],
    )?)?;
    changes.push((
        Mutation::RemoveLayer(layer.id.clone()),
        Mutation::RestoreLayer {
            position,
            id: layer.id.clone(),
            parent: layer.parent.clone().ok_or(DocumentError::InvalidDocument)?,
            name: layer.name.clone(),
            kind: layer.kind.clone(),
        },
    ));
    Ok(())
}

fn copy_tree(
    tx: &Tx<'_>,
    layer: &LiveLayer,
    all: &[LiveLayer],
    id: &str,
    name: &str,
    parent: &str,
    children: &BTreeMap<String, String>,
) -> Result<Vec<Change>> {
    let valid_parent = all.iter().any(|l| {
        l.id == parent
            && ((layer.kind == "patch" && l.kind == "set")
                || (layer.kind == "set" && l.kind == "project"))
    });
    let patches: Vec<_> = all
        .iter()
        .filter(|l| l.parent.as_deref() == Some(&layer.id))
        .collect();
    let mut ids: BTreeSet<&str> = all.iter().map(|l| l.id.as_str()).collect();
    if !valid_parent
        || name.trim().is_empty()
        || id.trim().is_empty()
        || !ids.insert(id)
        || patches.len() != children.len()
    {
        return Err(DocumentError::InvalidCommand);
    }
    let mut changes = Vec::new();
    copy_one(tx, &mut changes, layer, id, parent, name.trim())?;
    for p in patches {
        let new = children
            .get(&p.id)
            .filter(|id| !id.trim().is_empty() && ids.insert(id))
            .ok_or(DocumentError::InvalidCommand)?;
        copy_one(tx, &mut changes, p, new, id, &p.name)?;
    }
    Ok(changes)
}

pub(super) fn compile(tx: &Tx<'_>, edit: &LiveEdit) -> Result<Option<Vec<Change>>> {
    let changes = match edit {
        LiveEdit::RenameLayer { id, name } => {
            if name.trim().is_empty() {
                return Err(DocumentError::InvalidCommand);
            }
            let all = layers(tx)?;
            let layer = named_layer(&all, id)?;
            let rename = |name| Mutation::RenameLayer {
                id: id.clone(),
                name,
            };
            vec![(rename(name.trim().into()), rename(layer.name.clone()))]
        }
        LiveEdit::DeleteLayer { id } => {
            let all = layers(tx)?;
            let layer = named_layer(&all, id)?;
            let mut changes = Vec::new();
            for p in all.iter().filter(|l| l.parent.as_deref() == Some(id)) {
                delete_one(tx, &mut changes, p)?;
            }
            delete_one(tx, &mut changes, layer)?;
            changes
        }
        LiveEdit::CopyLayer {
            source,
            id,
            name,
            parent,
            patches,
        } => {
            let all = layers(tx)?;
            copy_tree(
                tx,
                named_layer(&all, source)?,
                &all,
                id,
                name,
                parent,
                patches,
            )?
        }
        _ => return Ok(None),
    };
    Ok(Some(changes))
}
