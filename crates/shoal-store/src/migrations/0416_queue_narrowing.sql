-- A queue entry keeps in core only what core's triggers and reads name: its
-- kind, state, repository, space, scope, execution and job. The start it
-- makes moves to the agents schema's queue_entries, keyed on the core row,
-- as one record by its kind, so a plan or environment the kind does not take
-- has no place. The rebuilt queue keeps its AUTOINCREMENT sequence.
CREATE TEMP TABLE kept_sequences AS SELECT name,seq FROM sqlite_sequence
    WHERE name='agent_queue';
PRAGMA legacy_alter_table=ON;

CREATE TABLE queue_entries (
    entry_id TEXT PRIMARY KEY REFERENCES agent_queue(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO queue_entries(entry_id,record)
    SELECT id,CASE kind
        WHEN 'launch' THEN json_patch(
            json_object('kind','launch','entry',json(record),'plan',json(plan),'env',json(env)),
            json_object('narrowing',json(narrowing),
                'issue_labels',json(nullif(issue_labels,'[]')),
                'source',json(source),'priority',priority))
        WHEN 'restore' THEN json_patch(
            json_object('kind','restore','entry',json(record)),
            json_object('env',json(env),'automatic',iif(automatic,json('true'),NULL)))
        ELSE json_object('kind','job','entry',json(record))
    END
        FROM agent_queue;

CREATE TABLE agent_queue_narrow (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK(kind IN ('launch','restore','job')),
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    execution_id TEXT UNIQUE,
    state TEXT NOT NULL CHECK(state IN ('queued','starting')),
    space_id TEXT,
    job TEXT CHECK (json_valid(job)),
    handle TEXT,
    scope_space_id TEXT,
    launch_scope_id TEXT GENERATED ALWAYS AS (iif(space_id IS NULL, scope_space_id, NULL))
        VIRTUAL,
    CHECK(CASE kind
        WHEN 'launch' THEN execution_id IS NULL AND job IS NULL AND handle IS NULL
        WHEN 'restore' THEN execution_id IS NOT NULL AND space_id IS NOT NULL
            AND job IS NULL AND handle IS NULL
        ELSE execution_id IS NULL AND job IS NOT NULL AND handle IS NOT NULL
    END),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(launch_scope_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO agent_queue_narrow(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,
        scope_space_id)
    SELECT seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id
        FROM agent_queue;
DROP TABLE agent_queue;
ALTER TABLE agent_queue_narrow RENAME TO agent_queue;
CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';
CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);
CREATE INDEX agent_queue_space ON agent_queue(space_id);

CREATE TRIGGER space_turn_retry_restore_ended AFTER DELETE ON agent_queue
WHEN OLD.execution_id IS NOT NULL BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.execution_id AND delivered=0
        AND NOT EXISTS (SELECT 1 FROM executions WHERE id=OLD.execution_id);
END;

PRAGMA legacy_alter_table=OFF;
DELETE FROM sqlite_sequence WHERE name='agent_queue';
INSERT INTO sqlite_sequence(name,seq) SELECT name,seq FROM kept_sequences;
DROP TABLE kept_sequences;
