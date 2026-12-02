-- The schema the migrations of the repositories schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-repositories -E 'test(a_new_database_takes)'

CREATE TABLE "contribution_grace" (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
