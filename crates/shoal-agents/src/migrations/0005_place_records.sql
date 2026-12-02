-- A place's watcher keeps its process, instance, kept completion and host
-- variables in one record, a started launch its workspace and time in a
-- record, and a queued close names its place only through its origin, which
-- a close queued with only a host and session takes from them.
PRAGMA legacy_alter_table=ON;

CREATE TABLE place_watchers_record (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    server TEXT NOT NULL,
    place TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY (space_id, host, server, place)
);
INSERT INTO place_watchers_record(space_id,host,server,place,record)
    SELECT w.space_id,w.host,w.server,w.place,
            json_patch('{}',json_object(
                'instance',w.instance,
                'kept_at',w.kept_at,
                'env',json((SELECT json_group_object(e.name,e.value) FROM place_watcher_env e
                    WHERE e.space_id=w.space_id AND e.host=w.host AND e.server=w.server
                        AND e.place=w.place HAVING COUNT(*)>0)),
                'watcher_pid',w.watcher_pid,
                'watcher_birth',w.watcher_birth))
        FROM place_watchers w ORDER BY w.rowid;
DROP TABLE place_watcher_env;
DROP TABLE place_watchers;
ALTER TABLE place_watchers_record RENAME TO place_watchers;

CREATE TABLE started_launches_record (
    entry_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO started_launches_record(entry_id,record)
    SELECT entry_id,json_object('workspace',workspace_id,'started_at',started_at)
        FROM started_launches;
DROP TABLE started_launches;
ALTER TABLE started_launches_record RENAME TO started_launches;

CREATE TABLE session_cleanup_origin (
    id TEXT PRIMARY KEY,
    owner TEXT NOT NULL CHECK (json_valid(owner)),
    origin TEXT NOT NULL CHECK (json_valid(origin))
);
INSERT INTO session_cleanup_origin(id,owner,origin)
    SELECT id,owner,COALESCE(origin,json_object('host',host,'place',name,'owned',json('true')))
        FROM session_cleanup;
DROP TABLE session_cleanup;
ALTER TABLE session_cleanup_origin RENAME TO session_cleanup;

PRAGMA legacy_alter_table=OFF;
