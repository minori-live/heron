use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiNoteChange {
    Insert(LiveMidiNote),
    Replace { id: String, note: LiveMidiNote },
    Delete { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiPlacement {
    pub channel_id: String,
    pub start_tick: u64,
    pub source_offset_ticks: u64,
    pub length_ticks: u64,
}

fn interval(start: u64, length: u64) -> bool {
    length > 0
        && start
            .checked_add(length)
            .is_some_and(|end| end <= i64::MAX as u64)
}

fn validate_placement(tx: &StorageTransaction<'_>, p: &MidiPlacement) -> Result<()> {
    if !interval(p.start_tick, p.length_ticks)
        || !interval(p.source_offset_ticks, p.length_ticks)
        || query(
            tx.connection(),
            "SELECT id FROM mixer_channel WHERE id=?1 AND visible=1 AND kind='instrument'",
            [text(&p.channel_id)],
        )?
        .is_empty()
    {
        return Err(DocumentError::InvalidCommand);
    }
    Ok(())
}

fn original_count(tx: &StorageTransaction<'_>, clip: &str) -> Result<i64> {
    let rows = query(
        tx.connection(),
        "SELECT c.note_count FROM midi_clip c JOIN musical_edit e ON e.id=c.edit_id WHERE c.id=?1 AND e.visible=1",
        [text(clip)],
    )?;
    rows.first().ok_or(DocumentError::InvalidCommand)?[0]
        .as_int()
        .ok_or(DocumentError::InvalidDocument)
}

fn note_exists(
    tx: &StorageTransaction<'_>,
    clip: &str,
    id: &str,
    original_count: i64,
) -> Result<bool> {
    let rows = query(
        tx.connection(),
        "SELECT n.note IS NOT NULL FROM midi_note_edit n JOIN musical_edit e ON e.id=n.edit_id
         WHERE n.clip_id=?1 AND n.note_id=?2 AND e.visible=1 ORDER BY e.revision DESC LIMIT 1",
        [text(clip), text(id)],
    )?;
    if let Some(row) = rows.first() {
        return Ok(row[0].as_int() == Some(1));
    }
    Ok(id
        .strip_prefix("source/")
        .and_then(|n| n.parse::<i64>().ok())
        .is_some_and(|n| n >= 0 && n < original_count && id == format!("source/{n}")))
}

impl StudioDocument {
    fn musical_edit(
        &mut self,
        digest: [u8; 32],
        expected: i64,
        op: &str,
        apply: impl FnOnce(&StorageTransaction<'_>) -> Result<()>,
    ) -> Result<i64> {
        self.working.edit(catalog::revision, |db| {
            let tx = db.transaction()?;
            let revision = match operation(&tx, op, expected, &digest)? {
                Operation::Replay(n) => return Ok(n),
                Operation::Apply(n) => n,
            };
            insert_edit(&tx, revision, op, None)?;
            apply(&tx)?;
            commit(tx, op, &digest, revision)
        })
    }

    /// Create an empty instrument region. The operation ID is its stable clip ID.
    pub fn create_midi_clip(
        &mut self,
        channel: &str,
        start_tick: u64,
        length_ticks: u64,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let p = MidiPlacement {
            channel_id: channel.to_owned(),
            start_tick,
            source_offset_ticks: 0,
            length_ticks,
        };
        let digest = request_digest(b"create-midi-clip", expected, &[&pack(&p)?]);
        self.musical_edit(digest,expected,op,|tx| {
            validate_placement(tx,&p)?;
            let events=pack(&ClipEvents{notes:Vec::new(),events:Vec::new()})?;
            query(tx.connection(),
                "INSERT INTO midi_clip(id,edit_id,channel_id,start_tick,length_ticks,note_count,events)
                 VALUES(?1,?1,?2,?3,?4,0,?5)",
                [text(op),text(channel),Value::from_i64(start_tick as i64),Value::from_i64(length_ticks as i64),blob(&events)?])?;
            Ok(())
        })
    }

    pub fn set_midi_placement(
        &mut self,
        clip: &str,
        p: &MidiPlacement,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let digest = request_digest(b"midi-placement", expected, &[clip.as_bytes(), &pack(p)?]);
        self.musical_edit(digest,expected,op,|tx|{
            original_count(tx,clip)?;
            validate_placement(tx,p)?;
            query(tx.connection(),
                "INSERT INTO midi_placement_edit(edit_id,clip_id,channel_id,start_tick,source_offset,length_ticks)
                 VALUES(?1,?2,?3,?4,?5,?6)",
                [text(op),text(clip),text(&p.channel_id),Value::from_i64(p.start_tick as i64),
                 Value::from_i64(p.source_offset_ticks as i64),Value::from_i64(p.length_ticks as i64)])?;
            Ok(())
        })
    }

    pub fn edit_midi_note(
        &mut self,
        clip: &str,
        change: &MidiNoteChange,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let digest = request_digest(b"midi-note", expected, &[clip.as_bytes(), &pack(change)?]);
        self.musical_edit(digest, expected, op, |tx| {
            let count = original_count(tx, clip)?;
            let (id, note) = match change {
                MidiNoteChange::Insert(note) => (format!("edit/{op}"), Some(note)),
                MidiNoteChange::Replace { id, note } => (id.clone(), Some(note)),
                MidiNoteChange::Delete { id } => (id.clone(), None),
            };
            if !matches!(change, MidiNoteChange::Insert(_)) && !note_exists(tx, clip, &id, count)? {
                return Err(DocumentError::InvalidCommand);
            }
            let value = match note {
                Some(note)
                    if interval(note.start_tick, note.duration_ticks)
                        && note.channel < 16
                        && note.key < 128
                        && (1..128).contains(&note.velocity)
                        && note.release_velocity < 128 =>
                {
                    blob(&pack(note)?)?
                }
                Some(_) => return Err(DocumentError::InvalidCommand),
                None => Value::Null,
            };
            query(
                tx.connection(),
                "INSERT INTO midi_note_edit(edit_id,clip_id,note_id,note) VALUES(?1,?2,?3,?4)",
                [text(op), text(clip), text(&id), value],
            )?;
            Ok(())
        })
    }
}

pub(super) fn apply_changes(
    tx: &StorageTransaction<'_>,
    clips: &mut [LiveMidiClip],
) -> Result<BTreeMap<String, Vec<String>>> {
    let placements=query(tx.connection(),
        "SELECT p.clip_id,p.channel_id,p.start_tick,p.source_offset,p.length_ticks
         FROM midi_placement_edit p JOIN musical_edit e ON p.edit_id=e.id WHERE e.visible=1 ORDER BY e.revision",[])?;
    let mut current = HashMap::new();
    for row in placements {
        current.insert(
            stored_string(&row[0])?,
            MidiPlacement {
                channel_id: stored_string(&row[1])?,
                start_tick: stored_tick(&row[2])?,
                source_offset_ticks: stored_tick(&row[3])?,
                length_ticks: stored_tick(&row[4])?,
            },
        );
    }
    let rows=query(tx.connection(),
        "SELECT n.clip_id,n.note_id,n.note FROM midi_note_edit n JOIN musical_edit e ON n.edit_id=e.id
         WHERE e.visible=1 ORDER BY e.revision",[])?;
    let mut changes: HashMap<String, BTreeMap<String, Option<LiveMidiNote>>> = HashMap::new();
    for row in rows {
        let note = if matches!(row[2], Value::Null) {
            None
        } else {
            Some(unpack(&row[2])?)
        };
        changes
            .entry(stored_string(&row[0])?)
            .or_default()
            .insert(stored_string(&row[1])?, note);
    }
    let mut ids = BTreeMap::new();
    for clip in clips {
        if let Some(p) = current.remove(&clip.id) {
            clip.channel_id = p.channel_id;
            clip.start_tick = p.start_tick;
            clip.source_offset_ticks = p.source_offset_ticks;
            clip.length_ticks = p.length_ticks;
        }
        let MidiNoteBatch::Inline { notes } = &mut clip.notes else {
            return Err(DocumentError::InvalidDocument);
        };
        let Some(mut delta) = changes.remove(&clip.id) else {
            ids.insert(
                clip.id.clone(),
                (0..notes.len()).map(|i| format!("source/{i}")).collect(),
            );
            continue;
        };
        let mut identified = Vec::with_capacity(notes.len());
        for (i, note) in notes.drain(..).enumerate() {
            let id = format!("source/{i}");
            if let Some(note) = delta.remove(&id).unwrap_or(Some(note)) {
                identified.push((id, note));
            }
        }
        identified.extend(
            delta
                .into_iter()
                .filter_map(|(id, note)| note.map(|n| (id, n))),
        );
        identified.sort_by(|(a_id, a), (b_id, b)| {
            (a.start_tick, a.channel, a.key, a_id).cmp(&(b.start_tick, b.channel, b.key, b_id))
        });
        let (keys, values) = identified.into_iter().unzip();
        ids.insert(clip.id.clone(), keys);
        *notes = values;
    }
    Ok(ids)
}
