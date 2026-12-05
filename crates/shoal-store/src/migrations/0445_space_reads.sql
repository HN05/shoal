-- A space no longer runs in another's worktree: a chat that ran in a
-- workspace's worktree reads it instead, and runs in its repository's
-- checkout. Only a space without a repository records the root_dir it
-- runs in. Dropping a column that a constraint and an index name takes a
-- rebuild, which drops the table's triggers, so they are made again here.
-- Other tables reference the spaces, so this rebuild runs with foreign keys
-- off. The field edits drop the workspace a removed chat ran in, and the
-- one a converting chat's kept row names.
CREATE TABLE spaces_read (
    id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    number INTEGER UNIQUE,
    narrowing TEXT CHECK (json_valid(narrowing)),
    root_dir TEXT,
    disposable INTEGER NOT NULL DEFAULT 0 CHECK(disposable IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    task TEXT CHECK(task IN ('seed_build')),
    CHECK(root_dir IS NULL OR repository_id IS NULL)
);
INSERT INTO spaces_read(id,repository_id,number,narrowing,root_dir,disposable,record,task)
    SELECT id,repository_id,number,narrowing,root_dir,disposable,record,task FROM spaces;

CREATE TABLE space_reads (
    reader_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    read_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    PRIMARY KEY(reader_id, read_id)
);
CREATE INDEX space_reads_read ON space_reads(read_id);
INSERT INTO space_reads(reader_id,read_id)
    SELECT id,within_id FROM spaces WHERE within_id IS NOT NULL;

-- Other tables' triggers name the spaces, which the rename leaves to name
-- the rebuilt table.
PRAGMA legacy_alter_table=ON;
DROP TABLE spaces;
ALTER TABLE spaces_read RENAME TO spaces;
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
