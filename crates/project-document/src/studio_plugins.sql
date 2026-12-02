CREATE TABLE IF NOT EXISTS studio_plugin(
    id TEXT PRIMARY KEY, channel TEXT NOT NULL REFERENCES mixer_channel(id), name TEXT NOT NULL,
    slot INTEGER NOT NULL CHECK(slot >= 0), instrument INTEGER NOT NULL CHECK(instrument IN (0,1)),
    locator BLOB NOT NULL, builtin TEXT, state_id INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)), visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
CREATE TABLE IF NOT EXISTS studio_plugin_chunk(state_id INTEGER NOT NULL, ordinal INTEGER NOT NULL, chunk_key TEXT NOT NULL,
    oid INTEGER NOT NULL UNIQUE, size INTEGER NOT NULL CHECK(size >= 0), PRIMARY KEY(state_id,ordinal));
CREATE TABLE IF NOT EXISTS studio_plugin_alias(slot_id TEXT PRIMARY KEY REFERENCES studio_plugin(id), alias TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS plugin_audio(slot_id TEXT PRIMARY KEY REFERENCES studio_plugin(id), routing BLOB NOT NULL);
