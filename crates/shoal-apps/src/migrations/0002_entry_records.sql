-- An entry's content type, revision and time, and the revision the next
-- change takes, move into records. An entry's bytes stay a column of their
-- own, which holds a blob so that their length counts bytes.
CREATE TABLE app_entries_record (
    app TEXT NOT NULL,
    scope TEXT NOT NULL CHECK(scope IN ('shared', 'device')),
    device TEXT NOT NULL DEFAULT '' CHECK(scope = 'device' OR device = ''),
    key TEXT NOT NULL,
    bytes BLOB NOT NULL CHECK(typeof(bytes) = 'blob'),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(app, scope, device, key)
);
INSERT INTO app_entries_record(app, scope, device, key, bytes, record)
    SELECT app, scope, device, key, CAST(bytes AS BLOB),
        json_object('content_type', content_type, 'revision', revision,
            'updated_at', updated_at)
    FROM app_entries;
DROP TABLE app_entries;
ALTER TABLE app_entries_record RENAME TO app_entries;

CREATE TABLE app_revisions_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO app_revisions_record(id, record)
    SELECT id, json_object('revision', revision) FROM app_revisions;
DROP TABLE app_revisions;
ALTER TABLE app_revisions_record RENAME TO app_revisions;
