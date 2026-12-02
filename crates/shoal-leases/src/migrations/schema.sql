-- The schema the migrations of the leases schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-leases -E 'test(a_new_database_takes)'

CREATE TABLE repository_resource_leases (
            lease_id TEXT PRIMARY KEY REFERENCES resource_leases(id) ON DELETE CASCADE,
            repository_id TEXT NOT NULL REFERENCES repositories(id), path TEXT NOT NULL
        );

CREATE TABLE "simulator_clean_requests" (
    id INTEGER PRIMARY KEY AUTOINCREMENT, request_id TEXT NOT NULL UNIQUE,
    workspace_id TEXT NOT NULL, status TEXT NOT NULL, record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "container_projects" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    project TEXT NOT NULL UNIQUE,
    runtime TEXT NOT NULL CHECK(runtime IN ('docker','podman')),
    compose TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('starting','running','stopped','failed')),
    acquirer TEXT NOT NULL CHECK(acquirer IN ('user','agent','demo')),
    acquirer_id TEXT NOT NULL,
    for_agent INTEGER NOT NULL DEFAULT 0 CHECK(for_agent IN (0,1)),
    reason TEXT,
    error TEXT
);

CREATE INDEX repository_resource_owner ON repository_resource_leases(repository_id);

CREATE INDEX clean_requests_workspace ON simulator_clean_requests(workspace_id,id);
