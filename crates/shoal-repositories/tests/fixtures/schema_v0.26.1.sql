-- The schema Shoal v0.26.1, the store's floor, wrote, which every migration
-- of the schema starts from:
-- `git show v0.26.1:crates/shoal-repositories/src/migrations/schema.sql`.

CREATE TABLE "contribution_grace" (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
