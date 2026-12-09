-- Repositories move into the store's records, so the tables that named one
-- by a foreign key refer to its record instead, as the core schema's table
-- references declare. The rebuilds keep the references of other tables
-- naming them, and run with foreign keys off, so dropping an old table
-- cascades to none of them. The repositories table stays, unread, for the
-- other schemas' tables that reference it until their own migrations
-- rebuild them, until the floor passes this migration.
PRAGMA legacy_alter_table=ON;

CREATE TABLE removed_spaces_rebuilt (
    space_id TEXT PRIMARY KEY,
    repository_id TEXT,
    expires_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO removed_spaces_rebuilt(space_id,repository_id,expires_at,record)
    SELECT space_id,repository_id,expires_at,record FROM "removed_spaces";
DROP TABLE "removed_spaces";
ALTER TABLE removed_spaces_rebuilt RENAME TO "removed_spaces";
CREATE INDEX removed_spaces_expiry ON removed_spaces(expires_at);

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
    END),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(launch_scope_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO agent_queue_rebuilt(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id)
    SELECT seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id FROM "agent_queue";
DROP TABLE "agent_queue";
ALTER TABLE agent_queue_rebuilt RENAME TO "agent_queue";
CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';
CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);
CREATE INDEX agent_queue_space ON agent_queue(space_id);

CREATE TABLE spaces_rebuilt (
    id TEXT PRIMARY KEY,
    repository_id TEXT,
    number INTEGER UNIQUE,
    narrowing TEXT CHECK (json_valid(narrowing)),
    root_dir TEXT,
    disposable INTEGER NOT NULL DEFAULT 0 CHECK(disposable IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    task TEXT CHECK(task IN ('seed_build','ci_job')),
    CHECK(root_dir IS NULL OR repository_id IS NULL)
);
INSERT INTO spaces_rebuilt(id,repository_id,number,narrowing,root_dir,disposable,record,task)
    SELECT id,repository_id,number,narrowing,root_dir,disposable,record,task FROM "spaces";
DROP TABLE "spaces";
ALTER TABLE spaces_rebuilt RENAME TO "spaces";
CREATE INDEX spaces_repository ON spaces(repository_id);
CREATE TRIGGER space_leaving BEFORE DELETE ON spaces BEGIN
    SELECT journal_append('child_removed', parent_id, json_object('id', OLD.id))
        FROM space_parents WHERE space_id=OLD.id;
END;
CREATE TRIGGER space_created AFTER INSERT ON spaces BEGIN
    SELECT journal_append('created', NEW.id, json_object());
    SELECT journal_append('ready', NEW.id, json_object())
        WHERE NEW.id IN (SELECT id FROM workspaces WHERE state='ready');
    SELECT journal_append('child_created', parent_id, json_object('id', NEW.id))
        FROM space_parents WHERE space_id=NEW.id;
END;

CREATE TABLE space_number_holds_rebuilt (
    request_id TEXT PRIMARY KEY,
    repository_id TEXT NOT NULL,
    number INTEGER NOT NULL
);
INSERT INTO space_number_holds_rebuilt(request_id,repository_id,number)
    SELECT request_id,repository_id,number FROM "space_number_holds";
DROP TABLE "space_number_holds";
ALTER TABLE space_number_holds_rebuilt RENAME TO "space_number_holds";
CREATE INDEX space_number_holds_number ON space_number_holds(number);

PRAGMA legacy_alter_table=OFF;
