-- A queue entry and a failed launch keep in a record each value that no
-- constraint, index or lifecycle of their row names: the name, agent, mode
-- and issue title of what they start, when they joined the queue, and an
-- entry's start, base and why its agent sleeps, or a failure's error. The
-- rebuilt queue keeps its AUTOINCREMENT sequence, so its sequence numbers
-- never fall.
CREATE TEMP TABLE kept_sequences AS SELECT name,seq FROM sqlite_sequence
    WHERE name='agent_queue';
PRAGMA legacy_alter_table=ON;

CREATE TABLE agent_queue_record (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK(kind IN ('launch','restore','job')),
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    plan TEXT CHECK (json_valid(plan)),
    env TEXT CHECK (json_valid(env)),
    execution_id TEXT UNIQUE,
    state TEXT NOT NULL CHECK(state IN ('queued','starting')),
    space_id TEXT,
    automatic INTEGER NOT NULL DEFAULT 0 CHECK(automatic IN (0,1)),
    job TEXT CHECK (json_valid(job)),
    handle TEXT,
    narrowing TEXT CHECK (json_valid(narrowing)),
    scope_space_id TEXT,
    priority INTEGER CHECK(priority BETWEEN 0 AND 100),
    issue_labels TEXT CHECK (json_valid(issue_labels)),
    source TEXT CHECK (json_valid(source)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    launch_scope_id TEXT GENERATED ALWAYS AS (iif(space_id IS NULL, scope_space_id, NULL))
        VIRTUAL,
    CHECK(CASE kind
        WHEN 'launch' THEN plan IS NOT NULL AND env IS NOT NULL AND execution_id IS NULL
            AND job IS NULL AND handle IS NULL
        WHEN 'restore' THEN plan IS NULL AND execution_id IS NOT NULL AND space_id IS NOT NULL
            AND job IS NULL AND handle IS NULL
        ELSE plan IS NULL AND env IS NULL AND execution_id IS NULL AND job IS NOT NULL
            AND handle IS NOT NULL
    END),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(launch_scope_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO agent_queue_record(seq,id,kind,repository_id,plan,env,execution_id,state,space_id,
        automatic,job,handle,narrowing,scope_space_id,priority,issue_labels,source,record)
    SELECT seq,id,kind,repository_id,plan,env,execution_id,state,space_id,automatic,job,handle,
            narrowing,scope_space_id,priority,issue_labels,source,
            json_patch('{}',json_object('name',name,'agent',agent,'created_at',created_at,
                'mode',mode,'issue_title',issue_title,'base_branch',base_branch,
                'seen_at',seen_at,'starts_at_once',iif(starts_at_once,json('true'),NULL),
                'stop_reason',stop_reason,'wakes_when',wakes_when))
        FROM agent_queue;
DROP TABLE agent_queue;
ALTER TABLE agent_queue_record RENAME TO agent_queue;
CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';
CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);
CREATE INDEX agent_queue_space ON agent_queue(space_id);

CREATE TRIGGER space_turn_retry_restore_ended AFTER DELETE ON agent_queue
WHEN OLD.execution_id IS NOT NULL BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.execution_id AND delivered=0
        AND NOT EXISTS (SELECT 1 FROM executions WHERE id=OLD.execution_id);
END;

CREATE TABLE failed_launches_record (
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
INSERT INTO failed_launches_record(id,space_id,repository_id,issue_labels,plan,env,narrowing,
        priority,source,record)
    SELECT id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,
            json_patch('{}',json_object('name',name,'agent',agent,'created_at',created_at,
                'mode',mode,'issue_title',issue_title,'scope',scope_space_id,'error',error,
                'failed_at',failed_at))
        FROM failed_launches;
DROP TABLE failed_launches;
ALTER TABLE failed_launches_record RENAME TO failed_launches;

PRAGMA legacy_alter_table=OFF;
DELETE FROM sqlite_sequence WHERE name='agent_queue';
INSERT INTO sqlite_sequence(name,seq) SELECT name,seq FROM kept_sequences;
DROP TABLE kept_sequences;
