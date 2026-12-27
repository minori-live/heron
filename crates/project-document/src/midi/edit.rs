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
        "SELECT c.note_count FROM midi_clip c JOIN musical_edit e ON e.id=c.edit_id LEFT JOIN midi_clip_hidden h ON h.clip_id=c.id WHERE c.id=?1 AND e.visible=1 AND coalesce(h.hidden,0)=0",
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
        "SELECT n.note IS NOT NULL FROM midi_all_note_edits n JOIN musical_edit e ON e.id=n.edit_id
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
        self.musical_edit(digest, expected, op, |tx| {
            validate_placement(tx, &p)?;
            let channels = crate::mixer_settings::visible_channels(tx.connection())?;
            let placements = current_placements(tx)?;
            let regions = query(
                tx.connection(),
                "SELECT c.id,c.channel_id FROM midi_clip c JOIN musical_edit e ON e.id=c.edit_id
                 LEFT JOIN midi_clip_hidden h ON h.clip_id=c.id WHERE e.visible=1 AND coalesce(h.hidden,0)=0",
                [],
            )?;
            let mut index = 1;
            for region in regions {
                let id = region[0].to_text().ok_or(DocumentError::InvalidDocument)?;
                let original = region[1].to_text().ok_or(DocumentError::InvalidDocument)?;
                let channel = placements.get(id).map_or(original, |p| &p.channel_id);
                if channels.contains(channel) {
                    index += 1;
                }
            }
            let events = pack(&ClipEvents {
                name: format!("MIDI Clip {index}"),
                notes: Vec::new(),
                events: Vec::new(),
            })?;
            query(
                tx.connection(),
                "INSERT INTO midi_clip(id,edit_id,channel_id,start_tick,length_ticks,note_count,events)
                 VALUES(?1,?1,?2,?3,?4,0,?5)",
                [text(op), text(channel), Value::from_i64(start_tick as i64), Value::from_i64(length_ticks as i64), blob(&events)?],
            )?;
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
        self.note_gesture(clip, std::slice::from_ref(change), digest, expected, op)
    }

    /// A multi-note gesture has one history entry, including when it is replayed.
    pub fn edit_midi_notes(
        &mut self,
        clip: &str,
        changes: &[MidiNoteChange],
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if changes.is_empty() {
            return Err(DocumentError::InvalidCommand);
        }
        let digest = request_digest(
            b"midi-notes",
            expected,
            &[clip.as_bytes(), &pack(&changes)?],
        );
        self.note_gesture(clip, changes, digest, expected, op)
    }

    fn note_gesture(
        &mut self,
        clip: &str,
        changes: &[MidiNoteChange],
        digest: [u8; 32],
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        self.musical_edit(digest, expected, op, |tx| {
            apply_note_changes(tx, clip, changes, op)
        })
    }

    pub fn edit_midi_note_groups(
        &mut self,
        groups: &BTreeMap<String, MidiClipGesture>,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if groups.is_empty() {
            return Err(DocumentError::InvalidCommand);
        }
        let digest = request_digest(b"midi-note-groups", expected, &[&pack(groups)?]);
        self.musical_edit(digest, expected, op, |tx| {
            for (clip, gesture) in groups {
                if let Some(p) = &gesture.placement {
                    gesture_placement(tx, op, clip, p, gesture.event_shift)?;
                }
                apply_note_changes(tx, clip, &gesture.changes, op)?;
            }
            Ok(())
        })
    }
}

fn gesture_placement(
    tx: &StorageTransaction<'_>,
    op: &str,
    clip: &str,
    p: &MidiPlacement,
    event_shift: u64,
) -> Result<()> {
    validate_placement(tx, p)?;
    query(
        tx.connection(),
        "INSERT INTO midi_gesture_placement(edit_id,clip_id,channel_id,start_tick,source_offset,length_ticks,event_shift)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        [
            text(op), text(clip), text(&p.channel_id),
            Value::from_i64(p.start_tick as i64),
            Value::from_i64(p.source_offset_ticks as i64),
            Value::from_i64(p.length_ticks as i64),
            Value::from_i64(i64::try_from(event_shift).map_err(|_|DocumentError::InvalidCommand)?),
        ],
    )?;
    Ok(())
}
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiClipGesture {
    pub changes: Vec<MidiNoteChange>,
    pub placement: Option<MidiPlacement>,
    pub event_shift: u64,
}
fn apply_note_changes(
    tx: &StorageTransaction<'_>,
    clip: &str,
    changes: &[MidiNoteChange],
    op: &str,
) -> Result<()> {
    let count = original_count(tx, clip)?;
    for (i, change) in changes.iter().enumerate() {
        let (id, note) = match change {
            MidiNoteChange::Insert(note) => (
                if i == 0 {
                    format!("edit/{op}")
                } else {
                    format!("edit/{op}/{i}")
                },
                Some(note),
            ),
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
            "INSERT INTO midi_note_batch_edit(edit_id,clip_id,note_id,note) VALUES(?1,?2,?3,?4)",
            [text(op), text(clip), text(&id), value],
        )?;
    }
    Ok(())
}
fn current_placements(tx: &StorageTransaction<'_>) -> Result<HashMap<String, MidiPlacement>> {
    let placements=query(tx.connection(),
        "SELECT p.clip_id,p.channel_id,p.start_tick,p.source_offset,p.length_ticks
         FROM (SELECT edit_id,clip_id,channel_id,start_tick,source_offset,length_ticks FROM midi_placement_edit UNION ALL SELECT edit_id,clip_id,channel_id,start_tick,source_offset,length_ticks FROM midi_gesture_placement) p JOIN musical_edit e ON p.edit_id=e.id WHERE e.visible=1 ORDER BY e.revision",[])?;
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
    Ok(current)
}

pub(super) fn apply_changes(
    tx: &StorageTransaction<'_>,
    clips: &mut [LiveMidiClip],
) -> Result<BTreeMap<String, Vec<String>>> {
    let mut current = current_placements(tx)?;
    let shifts = query(
        tx.connection(),
        "SELECT g.clip_id,sum(g.event_shift) FROM midi_gesture_placement g JOIN musical_edit e ON e.id=g.edit_id WHERE e.visible=1 AND g.event_shift<>0 GROUP BY g.clip_id",
        [],
    )?;
    for change in shifts {
        let id = stored_string(&change[0])?;
        let shift = stored_tick(&change[1])?;
        if let Some(c) = clips.iter_mut().find(|c| c.id == id) {
            for e in &mut c.events {
                e.tick = e
                    .tick
                    .checked_add(shift)
                    .ok_or(DocumentError::InvalidDocument)?;
            }
        }
    }
    let rows=query(tx.connection(),
        "SELECT n.clip_id,n.note_id,n.note FROM midi_all_note_edits n JOIN musical_edit e ON n.edit_id=e.id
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
        let notes = &mut clip.notes;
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

impl StudioDocument {
    pub fn copy_midi_region(
        &mut self,
        source: &LiveMidiClip,
        destination: &MidiPlacement,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        let digest = request_digest(
            b"copy-midi-region",
            expected,
            &[&pack(source)?, &pack(destination)?],
        );
        self.musical_edit(digest, expected, op, |tx| {
            let name = names::copy_name(tx, &source.id)?;
            insert_copy(tx, source, destination, name, op, op)
        })
    }

    /// Split the requested regions together. Each left half keeps the original
    /// identity and each right half gets independent, editable source events.
    pub fn split_midi_regions(
        &mut self,
        clips: &[String],
        tick: u64,
        expected: i64,
        op: &str,
    ) -> Result<i64> {
        if clips.is_empty() {
            return Err(DocumentError::InvalidCommand);
        }
        let digest = request_digest(
            b"split-midi-regions",
            expected,
            &[&pack(&clips)?, &tick.to_le_bytes()],
        );
        let arrangement = self.musical_arrangement()?;
        let mut sources: HashMap<_, _> = arrangement
            .midi_clips
            .iter()
            .map(|c| (c.id.as_str(), c))
            .collect();
        self.musical_edit(digest, expected, op, |tx| {
            for (index, id) in clips.iter().enumerate() {
                let source = sources
                    .remove(id.as_str())
                    .ok_or(DocumentError::InvalidCommand)?;
                let length = tick
                    .checked_sub(source.start_tick)
                    .filter(|n| *n > 0 && *n < source.length_ticks)
                    .ok_or(DocumentError::InvalidCommand)?;
                let mut p = MidiPlacement {
                    channel_id: source.channel_id.clone(),
                    start_tick: source.start_tick,
                    source_offset_ticks: source.source_offset_ticks,
                    length_ticks: length,
                };
                gesture_placement(tx, op, id, &p, 0)?;
                p.start_tick = tick;
                p.source_offset_ticks += length;
                p.length_ticks = source.length_ticks - length;
                let right = if index == 0 {
                    op.to_owned()
                } else {
                    format!("{op}/{index}")
                };
                let name = arrangement
                    .clip_names
                    .get(id)
                    .ok_or(DocumentError::InvalidDocument)?;
                insert_copy(tx, source, &p, name.clone(), &right, op)?;
            }
            Ok(())
        })
    }
}

fn insert_copy(
    tx: &StorageTransaction<'_>,
    source: &LiveMidiClip,
    destination: &MidiPlacement,
    name: String,
    id: &str,
    op: &str,
) -> Result<()> {
    validate_placement(tx, destination)?;
    let content = ClipEvents {
        name,
        notes: source.notes.clone(),
        events: source.events.clone(),
    };
    query(
        tx.connection(),
        "INSERT INTO midi_clip(id,edit_id,source_id,source_track,channel_id,start_tick,length_ticks,note_count,events)
         SELECT ?1,?2,source_id,source_track,?3,?4,?5,?6,?7 FROM midi_clip WHERE id=?8",
        [
            text(id), text(op), text(&destination.channel_id),
            Value::from_i64(destination.start_tick as i64),
            Value::from_i64(destination.length_ticks as i64),
            Value::from_i64(content.notes.len() as i64),
            blob(&pack(&content)?)?, text(&source.id),
        ],
    )?;
    query(
        tx.connection(),
        "INSERT INTO midi_clip_origin(clip_id,source_offset) VALUES(?1,?2)",
        [
            text(id),
            Value::from_i64(destination.source_offset_ticks as i64),
        ],
    )?;
    Ok(())
}
