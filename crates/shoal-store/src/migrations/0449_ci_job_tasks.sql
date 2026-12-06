-- A waiting CI job's space names its task, as a seed build's does. Widening
-- the task's CHECK takes a rebuild, which drops the table's triggers, so
-- they are made again here. Other tables reference the spaces, so this
-- rebuild runs with foreign keys off.
CREATE TABLE spaces_tasks (
    id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    number INTEGER UNIQUE,
    narrowing TEXT CHECK (json_valid(narrowing)),
    root_dir TEXT,
    disposable INTEGER NOT NULL DEFAULT 0 CHECK(disposable IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    task TEXT CHECK(task IN ('seed_build','ci_job')),
    CHECK(root_dir IS NULL OR repository_id IS NULL)
);
INSERT INTO spaces_tasks(id,repository_id,number,narrowing,root_dir,disposable,record,task)
    SELECT id,repository_id,number,narrowing,root_dir,disposable,record,task FROM spaces;
-- Other tables' triggers and views name the spaces, which the rename
-- leaves to name the rebuilt table.
PRAGMA legacy_alter_table=ON;
DROP TABLE spaces;
ALTER TABLE spaces_tasks RENAME TO spaces;
PRAGMA legacy_alter_table=OFF;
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
