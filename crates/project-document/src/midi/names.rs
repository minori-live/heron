use super::*;

pub(super) fn track_name(name: String, track: usize) -> String {
    if name.is_empty() {
        format!("MIDI Track {}", track + 1)
    } else {
        name
    }
}

pub(super) fn copy_name(tx: &StorageTransaction<'_>, id: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Title {
        name: String,
    }
    let rows = query(
        tx.connection(),
        "SELECT events FROM midi_clip WHERE id=?1",
        [text(id)],
    )?;
    let row = rows.first().ok_or(DocumentError::InvalidCommand)?;
    Ok(unpack::<Title>(&row[0])?.name)
}
