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
CREATE TABLE IF NOT EXISTS mixer_route_lane (kind TEXT NOT NULL, id TEXT NOT NULL, first_lane INTEGER NOT NULL CHECK(first_lane BETWEEN 1 AND 256), PRIMARY KEY(kind,id));
CREATE TABLE IF NOT EXISTS mixer_strip_setting (kind TEXT NOT NULL, id TEXT NOT NULL REFERENCES mixer_channel(id), value INTEGER NOT NULL, PRIMARY KEY(kind,id));
CREATE TABLE IF NOT EXISTS mixer_route_format (kind TEXT NOT NULL, id TEXT NOT NULL, stereo INTEGER NOT NULL CHECK(stereo IN (0,1)), PRIMARY KEY(kind,id));
CREATE TABLE IF NOT EXISTS mixer_send (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES mixer_channel(id),
    target_id TEXT NOT NULL REFERENCES mixer_channel(id),
    settings BLOB NOT NULL,
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1))
);
CREATE TABLE IF NOT EXISTS mixer_bus_input (id TEXT PRIMARY KEY REFERENCES mixer_channel(id),first_lane INTEGER NOT NULL CHECK(first_lane BETWEEN 1 AND 256),stereo INTEGER NOT NULL CHECK(stereo IN (0,1)),CHECK(first_lane+stereo<=256));
CREATE VIEW IF NOT EXISTS studio_bus_inputs AS
    SELECT c.id,COALESCE(i.first_lane,c.input_bus) AS lane,COALESCE(i.stereo,1) AS stereo
    FROM mixer_channel c LEFT JOIN mixer_bus_input i ON i.id=c.id WHERE c.visible=1 AND c.kind='aux';
CREATE VIEW IF NOT EXISTS studio_signal_routes AS
    SELECT r.kind,r.id,r.source,r.target,COALESCE(l.first_lane,d.input_bus) AS lane,
        COALESCE(f.stereo,CASE WHEN l.first_lane IS NULL AND d.kind='output' THEN 1 ELSE 0 END) AS stereo
    FROM (
        SELECT 'channel-output' AS kind,id,id AS source,output_id AS target FROM mixer_channel WHERE visible=1 AND output_id IS NOT NULL
        UNION ALL SELECT 'send-route',id,source_id,target_id FROM mixer_send WHERE visible=1
    ) r JOIN mixer_channel s ON s.id=r.source AND s.visible=1 JOIN mixer_channel d ON d.id=r.target
    LEFT JOIN mixer_route_lane l ON l.id=r.id AND l.kind=r.kind
    LEFT JOIN mixer_route_format f ON f.id=r.id AND f.kind=r.kind
    WHERE l.first_lane IS NOT NULL OR d.visible=1;
CREATE VIEW IF NOT EXISTS studio_signal_edges AS
    SELECT r.source,r.target FROM studio_signal_routes r WHERE r.lane IS NULL
    UNION ALL SELECT r.source,b.id FROM studio_signal_routes r JOIN studio_bus_inputs b
        ON b.lane<=r.lane+r.stereo AND b.lane+b.stereo>=r.lane;
CREATE TABLE IF NOT EXISTS studio_configuration_edit (
    edit_id TEXT PRIMARY KEY REFERENCES musical_edit(id),
    name TEXT NOT NULL,
    sample_rate INTEGER NOT NULL,
    aggregate_waveform INTEGER NOT NULL CHECK(aggregate_waveform IN (0,1))
);
CREATE TABLE IF NOT EXISTS workspace_note (
    scope TEXT PRIMARY KEY,
    content TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS midi_clip_hidden (
    clip_id TEXT PRIMARY KEY REFERENCES midi_clip(id),
    hidden INTEGER NOT NULL CHECK(hidden IN (0,1))
);
CREATE TABLE IF NOT EXISTS midi_note_batch_edit (
    edit_id TEXT NOT NULL REFERENCES musical_edit(id),
    clip_id TEXT NOT NULL REFERENCES midi_clip(id),
    note_id TEXT NOT NULL, note BLOB,
    PRIMARY KEY(edit_id,clip_id,note_id)
);
CREATE TABLE IF NOT EXISTS studio_timeline (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    end_tick INTEGER NOT NULL CHECK(end_tick>0)
);
INSERT OR IGNORE INTO studio_timeline VALUES(1,61440);
CREATE TABLE IF NOT EXISTS midi_clip_origin (
    clip_id TEXT PRIMARY KEY REFERENCES midi_clip(id),
    source_offset INTEGER NOT NULL CHECK(source_offset>=0)
);
CREATE TABLE IF NOT EXISTS midi_gesture_placement (
    edit_id TEXT NOT NULL REFERENCES musical_edit(id), clip_id TEXT NOT NULL REFERENCES midi_clip(id),
    channel_id TEXT NOT NULL REFERENCES mixer_channel(id), start_tick INTEGER NOT NULL,
    source_offset INTEGER NOT NULL, length_ticks INTEGER NOT NULL, event_shift INTEGER NOT NULL,
    PRIMARY KEY(edit_id,clip_id)
);
CREATE TABLE IF NOT EXISTS midi_import_channel (
    edit_id TEXT NOT NULL REFERENCES musical_edit(id),
    channel_id TEXT PRIMARY KEY REFERENCES mixer_channel(id)
);
CREATE INDEX IF NOT EXISTS midi_batch_by_clip ON midi_note_batch_edit(clip_id,note_id);
CREATE VIEW IF NOT EXISTS midi_all_note_edits AS
    SELECT edit_id,clip_id,note_id,note FROM midi_note_edit
    UNION ALL SELECT edit_id,clip_id,note_id,note FROM midi_note_batch_edit;
INSERT OR IGNORE INTO mixer_channel(id,name,sort_order,gain_db,kind,output_id,muted)
SELECT 'metronome','Metronome',coalesce(max(sort_order),0)+1,0,'instrument','output-1-2',1 FROM mixer_channel
HAVING EXISTS(SELECT 1 FROM mixer_channel WHERE id='output-1-2');
