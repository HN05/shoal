-- A space's turn count keeps its turn in a record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_turns_record (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_turns_record(space_id,record)
    SELECT space_id,json_object('turn',turn) FROM space_turns;
DROP TABLE space_turns;
ALTER TABLE space_turns_record RENAME TO space_turns;

PRAGMA legacy_alter_table=OFF;
