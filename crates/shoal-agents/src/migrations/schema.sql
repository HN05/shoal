-- The schema the migrations of the agents schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-agents -E 'test(a_new_database_takes)'

CREATE TABLE queue_entries (
    entry_id TEXT PRIMARY KEY REFERENCES agent_queue(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE saved_work (
    execution_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    stage TEXT NOT NULL CHECK(stage IN ('stopping','stopped','last_session','command')),
    restorer TEXT NOT NULL CHECK(restorer IN ('user','wrapper','queue')),
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE agent_sessions (
    execution_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE queue_waits (
    started_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX queue_waits_started ON queue_waits(started_at);
