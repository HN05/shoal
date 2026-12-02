-- The number a machine keeps for a space it imports moves into the row's
-- record.
CREATE TABLE hub_kept_numbers_record (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_kept_numbers_record(space_id, record)
    SELECT space_id, json_object('number', number) FROM hub_kept_numbers;
DROP TABLE hub_kept_numbers;
ALTER TABLE hub_kept_numbers_record RENAME TO hub_kept_numbers;
