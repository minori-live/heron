CREATE TABLE studio (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    format_version INTEGER NOT NULL,
    document_id BLOB NOT NULL,
    revision INTEGER NOT NULL CHECK (revision >= 0)
);
CREATE TABLE mixer_channel (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, sort_order INTEGER NOT NULL UNIQUE,
    gain_db REAL NOT NULL CHECK (gain_db >= -90 AND gain_db <= 12),
    kind TEXT NOT NULL CHECK(kind IN ('audio','instrument','aux','master','output')),
    output_id TEXT REFERENCES mixer_channel(id),
    input_bus INTEGER UNIQUE CHECK(input_bus IS NULL OR (input_bus BETWEEN 1 AND 255 AND input_bus%2=1)),
    pan REAL NOT NULL DEFAULT 0 CHECK(pan BETWEEN -1 AND 1),
    muted INTEGER NOT NULL DEFAULT 0 CHECK(muted IN (0,1)),
    soloed INTEGER NOT NULL DEFAULT 0 CHECK(soloed IN (0,1)),
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
CREATE TABLE asset (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, media_oid INTEGER NOT NULL UNIQUE,
    media_digest BLOB NOT NULL, sample_rate INTEGER NOT NULL CHECK(sample_rate>0),
    channels INTEGER NOT NULL CHECK(channels IN (1,2)), frame_count INTEGER NOT NULL CHECK(frame_count>0),
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
CREATE TABLE audio_clip (
    id TEXT PRIMARY KEY, asset_id TEXT NOT NULL REFERENCES asset(id),
    channel_id TEXT NOT NULL REFERENCES mixer_channel(id), start_frame INTEGER NOT NULL CHECK(start_frame >= 0),
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
CREATE TABLE document_operation (
    id TEXT PRIMARY KEY, request BLOB NOT NULL, revision INTEGER NOT NULL
);
CREATE TABLE edit_history (
    edit_revision INTEGER PRIMARY KEY, target_kind TEXT NOT NULL, target_id TEXT NOT NULL,
    old_value BLOB NOT NULL, new_value BLOB NOT NULL, undone INTEGER NOT NULL DEFAULT 0
);
INSERT INTO studio VALUES (1, 10, randomblob(16), 0);
INSERT INTO mixer_channel(id,name,sort_order,gain_db,kind) VALUES ('output-1-2','Output 1-2',2,0,'output');
INSERT INTO mixer_channel(id,name,sort_order,gain_db,kind) VALUES ('master','Master',1,0,'master');
INSERT INTO mixer_channel(id,name,sort_order,gain_db,kind,output_id) VALUES ('audio-1','Audio 1',0,0,'audio','output-1-2');
