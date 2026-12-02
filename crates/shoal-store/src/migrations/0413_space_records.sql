-- A space's name, mode and creation time move into its record: no SQL
-- constraint names them. The one writer of a name journals a rename, so
-- the trigger that did goes. Dropping a column a trigger reads takes a
-- rebuild, which drops the table's triggers, so the others are made again
-- here. Other tables reference the spaces, so this rebuild runs with
-- foreign keys off.
CREATE TABLE spaces_record (
    id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    number INTEGER UNIQUE,
    narrowing TEXT CHECK (json_valid(narrowing)),
    within_id TEXT REFERENCES workspaces(id),
    root_dir TEXT,
    disposable INTEGER NOT NULL DEFAULT 0 CHECK(disposable IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK(within_id IS NULL OR root_dir IS NULL)
);
INSERT INTO spaces_record(id,repository_id,number,narrowing,within_id,root_dir,disposable,record)
    SELECT id,repository_id,number,narrowing,within_id,root_dir,disposable,
        json_patch('{}', json_object('name', name, 'mode', mode, 'created_at', created_at))
    FROM spaces;
-- Other tables' triggers name the spaces, which the rename leaves to name
-- the rebuilt table.
PRAGMA legacy_alter_table=ON;
DROP TABLE spaces;
ALTER TABLE spaces_record RENAME TO spaces;
PRAGMA legacy_alter_table=OFF;
CREATE INDEX spaces_repository ON spaces(repository_id);
CREATE INDEX spaces_within ON spaces(within_id);

CREATE TRIGGER space_leaving BEFORE DELETE ON spaces BEGIN
    SELECT journal_append('child_removed', parent_id, json_object('id', OLD.id))
        FROM space_parents WHERE space_id=OLD.id;
END;

CREATE TRIGGER space_created AFTER INSERT ON spaces BEGIN
    UPDATE spaces SET number=(SELECT number FROM free_space_number)
        WHERE id=NEW.id AND number IS NULL;
    SELECT journal_append('created', NEW.id, json_object());
    SELECT journal_append('ready', NEW.id, json_object())
        WHERE NEW.id IN (SELECT id FROM workspaces WHERE state='ready');
    SELECT journal_append('child_created', parent_id, json_object('id', NEW.id))
        FROM space_parents WHERE space_id=NEW.id;
END;
