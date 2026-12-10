-- The schema the migrations of the agents schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-agents -E 'test(a_new_database_takes)'

CREATE TABLE queue_entries (
    entry_id TEXT PRIMARY KEY REFERENCES agent_queue(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE queue_waits (
    started_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX queue_waits_started ON queue_waits(started_at);
