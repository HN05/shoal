-- Why a port was reserved, and the member a resource lease was granted,
-- why and when, move into each row's record, beside the columns a key, a
-- CHECK or an index names.
PRAGMA legacy_alter_table=ON;

CREATE TABLE ports_record (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    port INTEGER NOT NULL UNIQUE CHECK(port BETWEEN 1 AND 65535),
    env_var TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(workspace_id, name),
    UNIQUE(workspace_id, env_var)
);
INSERT INTO ports_record(workspace_id,name,port,env_var,record)
    SELECT workspace_id,name,port,env_var,json_object('reason',reason) FROM ports;
DROP TABLE ports;
ALTER TABLE ports_record RENAME TO ports;

CREATE TABLE resource_leases_record (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    pool TEXT NOT NULL,
    name TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('permit','read','write')),
    acquirer TEXT NOT NULL CHECK(acquirer IN ('user','agent','demo')),
    acquirer_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    UNIQUE(workspace_id,pool,name),
    FOREIGN KEY(scope,pool) REFERENCES resource_pools(scope,name)
);
INSERT INTO resource_leases_record(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,
        record)
    SELECT id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,
        json_object('resource',resource,'reason',reason,'created_at',created_at)
    FROM resource_leases;
DROP TABLE resource_leases;
ALTER TABLE resource_leases_record RENAME TO resource_leases;
CREATE INDEX resource_lease_pool ON resource_leases(scope,pool);
CREATE INDEX resource_lease_acquirers ON resource_leases(acquirer_id);

PRAGMA legacy_alter_table=OFF;
