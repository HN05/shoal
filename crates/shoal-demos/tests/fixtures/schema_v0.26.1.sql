-- The schema Shoal v0.26.1, the store's floor, wrote, which every migration
-- of the schema starts from:
-- `git show v0.26.1:crates/shoal-demos/src/migrations/schema.sql`.

CREATE TABLE demo_starts (
    launch_id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('placing','running','failed')),
    error TEXT CHECK((state = 'failed') = (error IS NOT NULL)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE demo_launches (
    execution_id TEXT PRIMARY KEY REFERENCES demos(execution_id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "demo_viewers" (
    execution_id TEXT PRIMARY KEY REFERENCES demos(execution_id) ON DELETE CASCADE,
    serving INTEGER NOT NULL CHECK(serving IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE UNIQUE INDEX demo_start_claims ON demo_starts(workspace_id, name)
    WHERE state = 'placing';
