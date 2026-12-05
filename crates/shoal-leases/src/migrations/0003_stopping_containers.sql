-- A release records its Compose project stopping before `compose stop`
-- runs, so the state takes a value it did not.
CREATE TABLE container_projects_stopping (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    project TEXT NOT NULL UNIQUE,
    runtime TEXT NOT NULL CHECK(runtime IN ('docker','podman')),
    state TEXT NOT NULL CHECK(state IN ('starting','running','stopping','stopped','failed')),
    acquirer TEXT NOT NULL CHECK(acquirer IN ('user','agent','demo')),
    for_agent INTEGER NOT NULL DEFAULT 0 CHECK(for_agent IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO container_projects_stopping(workspace_id,project,runtime,state,acquirer,for_agent,
        record)
    SELECT workspace_id,project,runtime,state,acquirer,for_agent,record FROM container_projects;
DROP TABLE container_projects;
ALTER TABLE container_projects_stopping RENAME TO container_projects;
