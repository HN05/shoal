-- A space's turn retry keeps when it is due and the reset it waits past in
-- a record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_turn_retries_record (
    space_id TEXT PRIMARY KEY,
    execution_id TEXT NOT NULL,
    failure TEXT NOT NULL CHECK(failure IN ('rate_limited','overloaded','server_error')),
    attempt INTEGER NOT NULL CHECK(attempt > 0),
    delivered INTEGER NOT NULL CHECK(delivered IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_turn_retries_record(space_id,execution_id,failure,attempt,delivered,record)
    SELECT space_id,execution_id,failure,attempt,delivered,
            json_patch('{}',json_object('due_at',due_at,'resets_at',resets_at))
        FROM space_turn_retries;
DROP TABLE space_turn_retries;
ALTER TABLE space_turn_retries_record RENAME TO space_turn_retries;
CREATE INDEX space_turn_retries_execution ON space_turn_retries(execution_id);

PRAGMA legacy_alter_table=OFF;
