-- A hold's reason and time move into its record, beside the key and the
-- placer that a CHECK names.
CREATE TABLE space_holds_new (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    placed_by TEXT NOT NULL CHECK(placed_by IN ('user','agent')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,name)
);

INSERT INTO space_holds_new(space_id,name,placed_by,record)
SELECT space_id,name,placed_by,
    json_patch('{}', json_object('reason',reason,'created_at',created_at))
FROM space_holds;

DROP TABLE space_holds;

ALTER TABLE space_holds_new RENAME TO space_holds;
