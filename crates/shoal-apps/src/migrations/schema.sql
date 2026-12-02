-- The schema the migrations of the apps schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-apps -E 'test(a_new_database_takes)'

CREATE TABLE app_entries (
    app TEXT NOT NULL,
    scope TEXT NOT NULL CHECK(scope IN ('shared', 'device')),
    device TEXT NOT NULL DEFAULT '' CHECK(scope = 'device' OR device = ''),
    key TEXT NOT NULL,
    content_type TEXT NOT NULL,
    bytes BLOB NOT NULL,
    revision INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(app, scope, device, key)
);

CREATE TABLE app_revisions (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    revision INTEGER NOT NULL
);

INSERT INTO "app_revisions" VALUES (1, 0);
