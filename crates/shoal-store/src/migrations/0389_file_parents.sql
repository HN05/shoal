-- The files of a top-level space record space 0, its parent, as the parent
-- they were attached below, so every file records one. The rebuild keeps
-- each file's ID, and its index and triggers come back after it.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_files_parent (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    space TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    repository_id TEXT,
    source TEXT NOT NULL,
    name TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    attached_by TEXT CHECK (json_valid(attached_by)),
    title TEXT,
    root_dir TEXT,
    session TEXT CHECK (json_valid(session))
);
INSERT INTO space_files_parent(id,space_id,space,parent_id,repository_id,source,name,path,bytes,
        created_at,attached_by,title,root_dir,session)
    SELECT id,space_id,space,COALESCE(parent_id,'00000000-0000-0000-0000-000000000000'),repository_id,
            source,name,path,bytes,created_at,attached_by,title,root_dir,session
        FROM space_files;
DELETE FROM sqlite_sequence WHERE name='space_files_parent';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'space_files_parent', seq FROM sqlite_sequence WHERE name='space_files';
DROP TABLE space_files;
ALTER TABLE space_files_parent RENAME TO space_files;
CREATE INDEX space_files_space ON space_files(space_id, id);
CREATE TRIGGER file_added AFTER INSERT ON space_files BEGIN
    SELECT journal_append('file_added', NEW.space_id,
        json_object('id', NEW.id, 'space_id', NEW.space_id, 'space', NEW.space,
            'repository_id', NEW.repository_id, 'source', NEW.source, 'name', NEW.name,
            'title', NEW.title, 'path', NEW.path, 'bytes', NEW.bytes,
            'created_at', NEW.created_at, 'attached_by', json(NEW.attached_by),
            'session', json(NEW.session)));
END;
CREATE TRIGGER file_removed AFTER DELETE ON space_files BEGIN
    SELECT journal_append('file_removed', OLD.space_id,
        json_object('id', OLD.id, 'space_id', OLD.space_id, 'space', OLD.space,
            'repository_id', OLD.repository_id, 'source', OLD.source, 'name', OLD.name,
            'title', OLD.title, 'path', OLD.path, 'bytes', OLD.bytes,
            'created_at', OLD.created_at, 'attached_by', json(OLD.attached_by),
            'session', json(OLD.session)));
END;

PRAGMA legacy_alter_table=OFF;
