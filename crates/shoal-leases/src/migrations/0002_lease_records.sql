-- A Compose project's file, holder, reason and error, and the checkout a
-- repository lease borrows, move into each row's record, beside the
-- columns a key, a CHECK or an index names.
CREATE TABLE container_projects_record (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    project TEXT NOT NULL UNIQUE,
    runtime TEXT NOT NULL CHECK(runtime IN ('docker','podman')),
    state TEXT NOT NULL CHECK(state IN ('starting','running','stopped','failed')),
    acquirer TEXT NOT NULL CHECK(acquirer IN ('user','agent','demo')),
    for_agent INTEGER NOT NULL DEFAULT 0 CHECK(for_agent IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO container_projects_record(workspace_id,project,runtime,state,acquirer,for_agent,
        record)
    SELECT workspace_id,project,runtime,state,acquirer,for_agent,
        json_object('compose',compose,'acquirer_id',acquirer_id,'reason',reason,'error',error)
    FROM container_projects;
DROP TABLE container_projects;
ALTER TABLE container_projects_record RENAME TO container_projects;

CREATE TABLE repository_resource_leases_record (
    lease_id TEXT PRIMARY KEY REFERENCES resource_leases(id) ON DELETE CASCADE,
    repository_id TEXT NOT NULL REFERENCES repositories(id),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO repository_resource_leases_record(lease_id,repository_id,record)
    SELECT lease_id,repository_id,json_object('path',path) FROM repository_resource_leases;
DROP TABLE repository_resource_leases;
ALTER TABLE repository_resource_leases_record RENAME TO repository_resource_leases;
CREATE INDEX repository_resource_owner ON repository_resource_leases(repository_id);
