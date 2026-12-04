-- What a space saved for `shoal resume` moves from files under the state
-- directory into the store: a row per stopped agent, last session or stopped
-- command, and a row per running agent's reported session. The daemon
-- imports the files at startup, so the rows that only listed them go.
DROP TABLE saved_agents;

-- Each file the import took, until it is deleted, so a file whose deletion
-- failed is not imported again.
CREATE TABLE saved_file_imports (
    path TEXT PRIMARY KEY
);

CREATE TABLE saved_work (
    execution_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    stage TEXT NOT NULL CHECK(stage IN ('stopping','stopped','last_session','command')),
    restorer TEXT NOT NULL CHECK(restorer IN ('user','wrapper','queue')),
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE agent_sessions (
    execution_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
