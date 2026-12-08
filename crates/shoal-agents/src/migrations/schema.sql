-- The schema the migrations of the agents schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-agents -E 'test(a_new_database_takes)'

CREATE TABLE "repository_agent_environments" (
    repository_id TEXT NOT NULL,
    environment TEXT NOT NULL CHECK (json_valid(environment)),
    PRIMARY KEY(repository_id, environment)
);

CREATE TABLE "space_sleep" (
    space_id TEXT PRIMARY KEY,
    sleep TEXT NOT NULL CHECK(sleep IN ('turn','permanent')),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE execution_registrations (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "owned_places" (
    origin_host TEXT NOT NULL,
    server TEXT NOT NULL,
    origin_place TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY (origin_host, server, origin_place)
);

CREATE TABLE "failed_launches" (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL UNIQUE REFERENCES spaces(id) ON DELETE CASCADE,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    issue_labels TEXT CHECK (json_valid(issue_labels)),
    plan TEXT NOT NULL CHECK (json_valid(plan)),
    env TEXT NOT NULL CHECK (json_valid(env)),
    narrowing TEXT CHECK (json_valid(narrowing)),
    priority INTEGER CHECK(priority BETWEEN 0 AND 100),
    source TEXT CHECK (json_valid(source)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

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

CREATE TABLE "agent_stops" (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "agent_oom_kills" (
    space_id TEXT PRIMARY KEY,
    kills INTEGER NOT NULL CHECK(kills > 0),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;

CREATE TABLE "execution_subagents" (
    execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY (execution_id, agent_id)
);

CREATE TABLE "execution_subagent_requests" (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "execution_upstream_resets" (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "execution_unretried_turns" (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "machine_pause" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "machine_caffeine" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    level TEXT NOT NULL CHECK(level IN ('off','handover','finish','on')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "place_watchers" (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    server TEXT NOT NULL,
    place TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY (space_id, host, server, place)
);

CREATE TABLE "started_launches" (
    entry_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "session_cleanup" (
    id TEXT PRIMARY KEY,
    owner TEXT NOT NULL CHECK (json_valid(owner)),
    origin TEXT NOT NULL CHECK (json_valid(origin))
);

CREATE TABLE "space_engagement" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "reply_times" (
    id INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_wake_timers" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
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

CREATE TABLE execution_stop_requests (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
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

CREATE INDEX reply_times_space ON reply_times(space_id, id);

CREATE INDEX agent_operations_subjects ON agent_operations(subject, kind);

CREATE INDEX agent_operations_ages ON agent_operations(created_at);

CREATE INDEX agent_queue_blocker_targets ON agent_queue_blockers(kind, target);

CREATE INDEX queue_waits_started ON queue_waits(started_at);
