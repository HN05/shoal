-- A demo keeps in core only what core's triggers journal: its workspace,
-- name, whether its command ran, and a record of its preset and
-- environment. The rest of its launch, with when it started, moves to the
-- demos schema's demo_launches, keyed on the core row; the next migration
-- drops those fields from core's record.
CREATE TABLE demo_launches (
    execution_id TEXT PRIMARY KEY REFERENCES demos(execution_id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO demo_launches(execution_id,record)
    SELECT execution_id,
        json_set(json_remove(record,'$.preset','$.environment'),'$.started_at',started_at)
    FROM demos;
ALTER TABLE demos DROP COLUMN started_at;
