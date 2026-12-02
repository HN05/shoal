-- A space's turn retry keeps in core only what core's triggers read: the
-- execution it retries and whether it was delivered. Its failure, attempt and
-- times move to the agents schema's turn_retries, keyed on the core row.
PRAGMA legacy_alter_table=ON;

CREATE TABLE turn_retries (
    space_id TEXT PRIMARY KEY REFERENCES space_turn_retries(space_id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO turn_retries(space_id,record)
    SELECT space_id,json_patch(record,json_object('failure',failure,'attempt',attempt))
        FROM space_turn_retries;

CREATE TABLE space_turn_retries_narrow (
    space_id TEXT PRIMARY KEY,
    execution_id TEXT NOT NULL,
    delivered INTEGER NOT NULL CHECK(delivered IN (0,1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_turn_retries_narrow(space_id,execution_id,delivered)
    SELECT space_id,execution_id,delivered FROM space_turn_retries;
DROP TABLE space_turn_retries;
ALTER TABLE space_turn_retries_narrow RENAME TO space_turn_retries;
CREATE INDEX space_turn_retries_execution ON space_turn_retries(execution_id);

PRAGMA legacy_alter_table=OFF;
