-- Each change to the hub's copies of shared items takes a revision above
-- every other copy's, so no two copies share one.
CREATE UNIQUE INDEX hub_shared_items_revision ON hub_shared_items(revision);

-- The key of the hub a machine agreed a copy with, and the copy's revision,
-- move into the row's record.
CREATE TABLE shared_items_record (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(kind, key)
);
INSERT INTO shared_items_record(kind, key, value, record)
    SELECT kind, key, value, json_object('hub_key', hub_key, 'revision', revision)
    FROM shared_items;
DROP TABLE shared_items;
ALTER TABLE shared_items_record RENAME TO shared_items;
