-- A workspace's last checkpoint number moves into its record.
CREATE TABLE checkpoint_numbers_new (
    workspace_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);

INSERT INTO checkpoint_numbers_new(workspace_id,record)
SELECT workspace_id,json_object('last',last)
FROM checkpoint_numbers;

DROP TABLE checkpoint_numbers;

ALTER TABLE checkpoint_numbers_new RENAME TO checkpoint_numbers;
