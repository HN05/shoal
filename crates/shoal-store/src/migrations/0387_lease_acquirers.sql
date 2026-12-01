-- A lease the user acquired names space 0, which stands for them, as its
-- acquirer, so every lease names one: an agent's space, a demo's execution
-- or space 0. A resource lease is the user's unless its acquirer says
-- otherwise, as before. Both tables take a rebuild for that, and the
-- index of a resource lease's acquirers covers every row now.
PRAGMA legacy_alter_table=ON;

CREATE TABLE resource_leases_acquirer (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    pool TEXT NOT NULL,
    name TEXT NOT NULL,
    resource TEXT NOT NULL,
    reason TEXT,
    created_at INTEGER NOT NULL,
    mode TEXT NOT NULL DEFAULT 'permit' CHECK(mode IN ('permit','read','write')),
    acquirer TEXT NOT NULL DEFAULT 'user' CHECK(acquirer IN ('user','agent','demo')),
    acquirer_id TEXT NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000',
    UNIQUE(workspace_id,pool,name),
    FOREIGN KEY(scope,pool) REFERENCES resource_pools(scope,name)
);
INSERT INTO resource_leases_acquirer(id,workspace_id,scope,pool,name,resource,reason,created_at,
        mode,acquirer,acquirer_id)
    SELECT id,workspace_id,scope,pool,name,resource,reason,created_at,mode,acquirer,
            COALESCE(acquirer_id,'00000000-0000-0000-0000-000000000000')
        FROM resource_leases;
DROP TABLE resource_leases;
ALTER TABLE resource_leases_acquirer RENAME TO resource_leases;
CREATE INDEX resource_lease_pool ON resource_leases(scope,pool);
CREATE INDEX resource_lease_acquirers ON resource_leases(acquirer_id);

CREATE TABLE container_projects_acquirer (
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
INSERT INTO container_projects_acquirer(workspace_id,project,runtime,compose,state,acquirer,
        acquirer_id,for_agent,reason,error)
    SELECT workspace_id,project,runtime,compose,state,acquirer,
            COALESCE(acquirer_id,'00000000-0000-0000-0000-000000000000'),for_agent,reason,error
        FROM container_projects;
DROP TABLE container_projects;
ALTER TABLE container_projects_acquirer RENAME TO container_projects;

PRAGMA legacy_alter_table=OFF;
