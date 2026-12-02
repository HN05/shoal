-- An execution's stop, OOM kills, subagents, subagent requests, upstream
-- reset and unretried turn keep their values in a record. A stop's turn,
-- which nothing read, goes.
PRAGMA legacy_alter_table=ON;

CREATE TABLE agent_stops_record (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO agent_stops_record(execution_id,record)
    SELECT execution_id,json_object('reason',reason,'resumes_when',resumes_when)
        FROM agent_stops;
DROP TABLE agent_stops;
ALTER TABLE agent_stops_record RENAME TO agent_stops;

CREATE TABLE agent_oom_kills_record (
    space_id TEXT PRIMARY KEY,
    kills INTEGER NOT NULL CHECK(kills > 0),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
INSERT INTO agent_oom_kills_record(space_id,kills,record)
    SELECT space_id,kills,json_object('killed_at',killed_at,'execution',execution_id)
        FROM agent_oom_kills;
DROP TABLE agent_oom_kills;
ALTER TABLE agent_oom_kills_record RENAME TO agent_oom_kills;

CREATE TABLE execution_subagents_record (
    execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY (execution_id, agent_id)
);
INSERT INTO execution_subagents_record(execution_id,agent_id,record)
    SELECT execution_id,agent_id,
            json_object('started_at',started_at,'starts',starts,'stops',stops)
        FROM execution_subagents;
DROP TABLE execution_subagents;
ALTER TABLE execution_subagents_record RENAME TO execution_subagents;

CREATE TABLE execution_subagent_requests_record (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO execution_subagent_requests_record(execution_id,record)
    SELECT execution_id,json_object('at',at) FROM execution_subagent_requests;
DROP TABLE execution_subagent_requests;
ALTER TABLE execution_subagent_requests_record RENAME TO execution_subagent_requests;

CREATE TABLE execution_upstream_resets_record (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO execution_upstream_resets_record(execution_id,record)
    SELECT execution_id,json_object('resets_at',resets_at) FROM execution_upstream_resets;
DROP TABLE execution_upstream_resets;
ALTER TABLE execution_upstream_resets_record RENAME TO execution_upstream_resets;

CREATE TABLE execution_unretried_turns_record (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO execution_unretried_turns_record(execution_id,record)
    SELECT execution_id,json_object('failure',failure) FROM execution_unretried_turns;
DROP TABLE execution_unretried_turns;
ALTER TABLE execution_unretried_turns_record RENAME TO execution_unretried_turns;

PRAGMA legacy_alter_table=OFF;
