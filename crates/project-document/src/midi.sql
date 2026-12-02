CREATE TABLE IF NOT EXISTS midi_source (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, media_oid INTEGER NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS musical_edit (
    id TEXT PRIMARY KEY,
    revision INTEGER NOT NULL UNIQUE,
    tempo_map BLOB,
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
CREATE TABLE IF NOT EXISTS midi_clip (
    id TEXT PRIMARY KEY, edit_id TEXT NOT NULL REFERENCES musical_edit(id),
    source_id TEXT REFERENCES midi_source(id), source_track INTEGER CHECK(source_track>=0),
    channel_id TEXT NOT NULL REFERENCES mixer_channel(id), start_tick INTEGER NOT NULL CHECK(start_tick>=0),
    length_ticks INTEGER NOT NULL CHECK(length_ticks>0), note_count INTEGER NOT NULL CHECK(note_count>=0), events BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS midi_clip_by_edit ON midi_clip(edit_id);
CREATE TABLE IF NOT EXISTS key_signature_edit (
    edit_id TEXT PRIMARY KEY REFERENCES musical_edit(id), events BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS midi_note_edit (
    edit_id TEXT PRIMARY KEY REFERENCES musical_edit(id), clip_id TEXT NOT NULL REFERENCES midi_clip(id),
    note_id TEXT NOT NULL, note BLOB
);
CREATE INDEX IF NOT EXISTS midi_note_by_clip ON midi_note_edit(clip_id,note_id);
CREATE TABLE IF NOT EXISTS midi_placement_edit (
    edit_id TEXT PRIMARY KEY REFERENCES musical_edit(id), clip_id TEXT NOT NULL REFERENCES midi_clip(id),
    channel_id TEXT NOT NULL REFERENCES mixer_channel(id), start_tick INTEGER NOT NULL CHECK(start_tick>=0),
    source_offset INTEGER NOT NULL CHECK(source_offset>=0), length_ticks INTEGER NOT NULL CHECK(length_ticks>0)
);
