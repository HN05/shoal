-- A scope token keeps whether its chat's agent carries it in a record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_scopes_record (
    token TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO space_scopes_record(token,space_id,record)
    SELECT token,space_id,json_object('agent',json(iif(agent,'true','false'))) FROM space_scopes;
DROP TABLE space_scopes;
ALTER TABLE space_scopes_record RENAME TO space_scopes;
CREATE INDEX space_scopes_space ON space_scopes(space_id);

PRAGMA legacy_alter_table=OFF;
