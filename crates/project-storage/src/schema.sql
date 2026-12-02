BEGIN;
CREATE TABLE heron_storage_format(version INTEGER PRIMARY KEY CHECK(version = 1));
INSERT INTO heron_storage_format VALUES (1);
CREATE TABLE pg_largeobject_metadata(
    oid INTEGER PRIMARY KEY CHECK(oid BETWEEN 1 AND 4294967295),
    byte_length INTEGER NOT NULL CHECK(byte_length >= 0),
    base_offset INTEGER,
    base_length INTEGER NOT NULL DEFAULT 0 CHECK(base_length >= 0)
);
CREATE TABLE heron_lo_data(id INTEGER PRIMARY KEY, bytes BLOB NOT NULL);
CREATE TABLE heron_lo_chunks(
    oid INTEGER NOT NULL,
    chunk_no INTEGER NOT NULL,
    payload_id INTEGER NOT NULL,
    PRIMARY KEY (oid, chunk_no)
);
COMMIT;
