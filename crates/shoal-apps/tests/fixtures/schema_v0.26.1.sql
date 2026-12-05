-- The schema Shoal v0.26.1, the store's floor, wrote, which every migration
-- of the schema starts from:
-- `git show v0.26.1:crates/shoal-apps/src/migrations/schema.sql`.

CREATE TABLE "app_entries" (
    app TEXT NOT NULL,
    scope TEXT NOT NULL CHECK(scope IN ('shared', 'device')),
    device TEXT NOT NULL DEFAULT '' CHECK(scope = 'device' OR device = ''),
    key TEXT NOT NULL,
    bytes BLOB NOT NULL CHECK(typeof(bytes) = 'blob'),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(app, scope, device, key)
);

CREATE TABLE "app_revisions" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);

INSERT INTO "app_revisions" VALUES (1, '{"revision":0}');
