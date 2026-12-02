CREATE TABLE IF NOT EXISTS audio_clip_region (
    clip_id TEXT PRIMARY KEY REFERENCES audio_clip(id),
    settings BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS track_freeze (
    channel_id TEXT PRIMARY KEY REFERENCES mixer_channel(id),
    settings BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS track_input (
    channel_id TEXT PRIMARY KEY REFERENCES mixer_channel(id),
    settings BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS mixer_send (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES mixer_channel(id),
    target_id TEXT NOT NULL REFERENCES mixer_channel(id),
    settings BLOB NOT NULL,
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
