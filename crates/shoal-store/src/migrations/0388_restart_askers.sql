-- A restart the user asked for names space 0, which stands for them, as the
-- space that asked, so every restart names one.
PRAGMA legacy_alter_table=ON;

CREATE TABLE agent_restarts_asker (
    space_id TEXT PRIMARY KEY,
    restart TEXT NOT NULL CHECK (json_valid(restart)),
    asked_by TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    generation TEXT NOT NULL,
    execution TEXT NOT NULL,
    begun INTEGER NOT NULL DEFAULT 0 CHECK(begun IN (0,1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO agent_restarts_asker(space_id,restart,asked_by,recorded_at,generation,execution,begun)
    SELECT space_id,restart,COALESCE(asked_by,'00000000-0000-0000-0000-000000000000'),recorded_at,
            generation,execution,begun
        FROM agent_restarts;
DROP TABLE agent_restarts;
ALTER TABLE agent_restarts_asker RENAME TO agent_restarts;

PRAGMA legacy_alter_table=OFF;
