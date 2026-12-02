-- A workspace's last check against its default conflict target moves
-- into one record, which takes in the files it found.
CREATE TABLE changed_on_both_sides_new (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

INSERT INTO changed_on_both_sides_new(workspace_id,record)
SELECT workspace_id,
    json_object('target',target,'target_commit',target_commit,'head',head,
        'files',json(files))
FROM changed_on_both_sides;

DROP TABLE changed_on_both_sides;

ALTER TABLE changed_on_both_sides_new RENAME TO changed_on_both_sides;
