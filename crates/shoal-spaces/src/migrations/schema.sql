-- The schema the migrations of the spaces schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-spaces -E 'test(a_new_database_takes)'

CREATE TABLE "checkpoints" (
    workspace_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(workspace_id, number)
);

CREATE TABLE "merges" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    method TEXT NOT NULL CHECK(method IN ('merge','rebase','squash')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX checkpoints_expiry ON checkpoints(repository_id, expires_at);
