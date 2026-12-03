CREATE TABLE live_document (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    format_version INTEGER NOT NULL,
    document_id BLOB NOT NULL,
    revision INTEGER NOT NULL CHECK(revision>=0)
);
CREATE TABLE live_layer (
    id TEXT PRIMARY KEY, parent TEXT, name TEXT NOT NULL, kind TEXT NOT NULL
);
CREATE TABLE live_plugin (
    id TEXT PRIMARY KEY, channel TEXT NOT NULL, slot INTEGER NOT NULL, locator BLOB NOT NULL,
    role TEXT NOT NULL, UNIQUE(channel,role,slot)
);
CREATE TABLE live_channel(id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, output TEXT);
CREATE TABLE plugin_audio(slot_id TEXT PRIMARY KEY, routing BLOB NOT NULL);
CREATE TABLE live_send(id TEXT PRIMARY KEY, source TEXT NOT NULL, destination TEXT NOT NULL, tap TEXT NOT NULL);
CREATE TABLE live_hardware_input(channel TEXT PRIMARY KEY, inputs BLOB NOT NULL);
CREATE TABLE live_midi_route(channel TEXT PRIMARY KEY, route BLOB NOT NULL);
CREATE TABLE live_channel_color(channel TEXT PRIMARY KEY,rgb INTEGER NOT NULL CHECK(rgb BETWEEN 0 AND 16777215));
CREATE TABLE live_monitor(channel TEXT PRIMARY KEY,enabled INTEGER NOT NULL);
INSERT INTO live_monitor VALUES('audio-1',0);
CREATE TABLE live_output(channel TEXT PRIMARY KEY, ports BLOB NOT NULL);
INSERT INTO live_output VALUES('output-1-2',X'920102');
CREATE TABLE live_configuration(singleton INTEGER PRIMARY KEY CHECK(singleton=1), settings BLOB NOT NULL);
CREATE TABLE live_midi_binding(id TEXT PRIMARY KEY, data BLOB NOT NULL);
INSERT INTO live_channel VALUES('master','Master','master',NULL);
INSERT INTO live_channel VALUES('output-1-2','Output 1-2','output',NULL);
INSERT INTO live_channel VALUES('audio-1','Audio 1','audio','output-1-2');
INSERT INTO live_hardware_input VALUES('audio-1',X'920102');
CREATE TABLE live_field (
    layer TEXT NOT NULL, target BLOB NOT NULL,
    scalar REAL, state_oid INTEGER,
    CHECK((scalar IS NULL) <> (state_oid IS NULL)),
    PRIMARY KEY(layer,target)
);
CREATE TABLE live_receipt (id TEXT PRIMARY KEY, request BLOB NOT NULL, revision INTEGER NOT NULL);
CREATE TABLE live_history (
    revision INTEGER PRIMARY KEY, forward BLOB NOT NULL, inverse BLOB NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE live_history_state (revision INTEGER NOT NULL, oid INTEGER NOT NULL, PRIMARY KEY(revision,oid));
INSERT INTO live_document VALUES(1,4,randomblob(16),0);
INSERT INTO live_layer VALUES ('project',NULL,'Project','project');
