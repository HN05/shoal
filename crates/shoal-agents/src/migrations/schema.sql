-- The schema the migrations of the agents schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-agents -E 'test(a_new_database_takes)'

CREATE TABLE turn_retries (
    space_id TEXT PRIMARY KEY REFERENCES space_turn_retries(space_id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE agent_states (
    space_id TEXT PRIMARY KEY REFERENCES space_agent_state(space_id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE queue_entries (
    entry_id TEXT PRIMARY KEY REFERENCES agent_queue(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_turns" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE agent_operations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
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

CREATE TABLE "agent_queue_blockers" (
    entry_id TEXT NOT NULL REFERENCES agent_queue(id) ON DELETE CASCADE,
    kind TEXT NOT NULL
        CHECK(kind IN ('space','launch','issue','pr','ci_run','setup')),
    target TEXT NOT NULL,
    PRIMARY KEY(entry_id, kind, target)
);

CREATE TABLE queue_waits (
    started_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "failed_launches" (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL UNIQUE REFERENCES spaces(id) ON DELETE CASCADE,
    repository_id TEXT,
    issue_labels TEXT CHECK (json_valid(issue_labels)),
    plan TEXT NOT NULL CHECK (json_valid(plan)),
    env TEXT NOT NULL CHECK (json_valid(env)),
    narrowing TEXT CHECK (json_valid(narrowing)),
    priority INTEGER CHECK(priority BETWEEN 0 AND 100),
    source TEXT CHECK (json_valid(source)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX agent_operations_subjects ON agent_operations(subject, kind);

CREATE INDEX agent_operations_ages ON agent_operations(created_at);

CREATE INDEX agent_queue_blocker_targets ON agent_queue_blockers(kind, target);

CREATE INDEX queue_waits_started ON queue_waits(started_at);
