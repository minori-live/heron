CREATE TABLE IF NOT EXISTS studio_track_order (
    channel_id TEXT PRIMARY KEY REFERENCES mixer_channel(id),
    track_id TEXT NOT NULL UNIQUE,
    sort_order INTEGER
);
CREATE VIEW IF NOT EXISTS studio_arrangement_tracks AS
SELECT c.id AS channel_id, o.sort_order AS stored_order,
       COALESCE(o.sort_order, c.sort_order) AS position,
       COALESCE(o.track_id, 'track:' || c.id) AS track_id
FROM mixer_channel c LEFT JOIN studio_track_order o ON o.channel_id=c.id
WHERE c.visible=1 AND c.kind IN ('audio','instrument') AND c.id<>'metronome';
