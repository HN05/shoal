-- What an attached file's row keeps beside its keys, home and path moves
-- into its record. Its home and parent stay typed: attached files grow
-- with history, and queries find them by those, which indexes serve. The
-- rebuild keeps each file's ID, and its index and triggers come back after
-- it, the triggers passing the record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_files_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    repository_id TEXT,
    root_dir TEXT,
    path TEXT NOT NULL UNIQUE,
    attached_by TEXT CHECK (json_valid(attached_by)),
    session TEXT CHECK (json_valid(session)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO space_files_record(id,space_id,parent_id,repository_id,root_dir,path,attached_by,
        session,record)
    SELECT id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,
            json_patch('{}', json_object('space', space, 'source', source, 'name', name,
                'title', title, 'bytes', bytes, 'created_at', created_at))
        FROM space_files;
DELETE FROM sqlite_sequence WHERE name='space_files_record';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'space_files_record', seq FROM sqlite_sequence WHERE name='space_files';
DROP TABLE space_files;
ALTER TABLE space_files_record RENAME TO space_files;
CREATE INDEX space_files_space ON space_files(space_id, id);
CREATE INDEX space_files_home ON space_files(repository_id, root_dir);
CREATE INDEX space_files_parent ON space_files(parent_id);
CREATE TRIGGER file_added AFTER INSERT ON space_files BEGIN
    SELECT journal_append('file_added', NEW.space_id,
        json_object('id', NEW.id, 'space_id', NEW.space_id,
            'repository_id', NEW.repository_id, 'path', NEW.path,
            'attached_by', json(NEW.attached_by), 'session', json(NEW.session),
            'record', json(NEW.record)));
END;
CREATE TRIGGER file_removed AFTER DELETE ON space_files BEGIN
    SELECT journal_append('file_removed', OLD.space_id,
        json_object('id', OLD.id, 'space_id', OLD.space_id,
            'repository_id', OLD.repository_id, 'path', OLD.path,
            'attached_by', json(OLD.attached_by), 'session', json(OLD.session),
            'record', json(OLD.record)));
END;

PRAGMA legacy_alter_table=OFF;
