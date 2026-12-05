-- The schema Shoal v0.26.1, the store's floor, wrote, which every migration
-- of the schema starts from:
-- `git show v0.26.1:crates/shoal-leases/src/migrations/schema.sql`.

CREATE TABLE "simulator_clean_requests" (
    id INTEGER PRIMARY KEY AUTOINCREMENT, request_id TEXT NOT NULL UNIQUE,
    workspace_id TEXT NOT NULL, status TEXT NOT NULL, record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "container_projects" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    project TEXT NOT NULL UNIQUE,
    runtime TEXT NOT NULL CHECK(runtime IN ('docker','podman')),
    state TEXT NOT NULL CHECK(state IN ('starting','running','stopped','failed')),
    acquirer TEXT NOT NULL CHECK(acquirer IN ('user','agent','demo')),
    for_agent INTEGER NOT NULL DEFAULT 0 CHECK(for_agent IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "repository_resource_leases" (
    lease_id TEXT PRIMARY KEY REFERENCES resource_leases(id) ON DELETE CASCADE,
    repository_id TEXT NOT NULL REFERENCES repositories(id),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX clean_requests_workspace ON simulator_clean_requests(workspace_id,id);

CREATE INDEX repository_resource_owner ON repository_resource_leases(repository_id);
