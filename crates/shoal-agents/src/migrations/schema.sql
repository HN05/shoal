-- The schema the migrations of the agents schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-agents -E 'test(a_new_database_takes)'

CREATE TABLE started_launches (
    entry_id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    started_at INTEGER NOT NULL
);

CREATE TABLE reply_times (
    id INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL,
    seconds INTEGER NOT NULL
);

CREATE TABLE "repository_agent_environments" (
    repository_id TEXT NOT NULL,
    environment TEXT NOT NULL CHECK (json_valid(environment)),
    PRIMARY KEY(repository_id, environment)
);

CREATE TABLE "session_cleanup" (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    name TEXT NOT NULL,
    owner TEXT NOT NULL CHECK (json_valid(owner))
, origin TEXT CHECK (json_valid(origin)));

CREATE TABLE place_watchers (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    server TEXT NOT NULL,
    place TEXT NOT NULL,
    instance TEXT,
    kept_at TEXT,
    watcher_pid INTEGER NOT NULL,
    watcher_birth TEXT NOT NULL,
    PRIMARY KEY (space_id, host, server, place)
);

CREATE TABLE place_watcher_env (
    space_id TEXT NOT NULL,
    host TEXT NOT NULL,
    server TEXT NOT NULL,
    place TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (space_id, host, server, place, name),
    FOREIGN KEY (space_id, host, server, place)
        REFERENCES place_watchers(space_id, host, server, place) ON DELETE CASCADE
);

CREATE TABLE "space_sleep" (
    space_id TEXT PRIMARY KEY,
    sleep TEXT NOT NULL CHECK(sleep IN ('turn','permanent')),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_wake_timers" (
    space_id TEXT PRIMARY KEY,
    due_at INTEGER NOT NULL,
    message TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_engagement" (
    space_id TEXT PRIMARY KEY,
    interacted_at INTEGER,
    turn_ended_at INTEGER,
    previous_turn_ended_at INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "agent_queue_blockers" (
    entry_id TEXT NOT NULL REFERENCES agent_queue(id) ON DELETE CASCADE,
    kind TEXT NOT NULL
        CHECK(kind IN ('space','launch','issue','pr','ci_run','setup','placement')),
    target TEXT NOT NULL,
    PRIMARY KEY(entry_id, kind, target)
);

CREATE TABLE "agent_restarts" (
    space_id TEXT PRIMARY KEY,
    restart TEXT NOT NULL CHECK (json_valid(restart)),
    asked_by TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    generation TEXT NOT NULL,
    execution TEXT NOT NULL,
    begun INTEGER NOT NULL DEFAULT 0 CHECK(begun IN (0,1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE saved_agents (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    execution_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('stopped','last_session')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, execution_id, kind)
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

CREATE INDEX reply_times_space ON reply_times(space_id, id);

CREATE INDEX agent_queue_blocker_targets ON agent_queue_blockers(kind, target);
