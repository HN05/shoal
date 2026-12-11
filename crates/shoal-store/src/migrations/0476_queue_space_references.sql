-- Spaces move into the store's records, so the queue's entries refer to
-- their space's record instead of its row, as the core schema's table
-- references declare. The rebuild runs with foreign keys off, so dropping
-- the old table cascades to nothing.
PRAGMA legacy_alter_table=ON;

CREATE TABLE agent_queue_rebuilt (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK(kind IN ('launch','restore','job')),
    repository_id TEXT,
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
    END)
);
INSERT INTO agent_queue_rebuilt(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id)
    SELECT seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id FROM "agent_queue";
DROP TABLE "agent_queue";
ALTER TABLE agent_queue_rebuilt RENAME TO "agent_queue";
CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';
CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);
CREATE INDEX agent_queue_space ON agent_queue(space_id);

PRAGMA legacy_alter_table=OFF;
