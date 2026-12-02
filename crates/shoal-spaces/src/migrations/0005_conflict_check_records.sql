-- What a pair's last conflict check covered moves into its record, beside
-- the pair.
CREATE TABLE conflicts_between_spaces_new (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    other_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(workspace_id, other_id)
);

INSERT INTO conflicts_between_spaces_new(workspace_id,other_id,record)
SELECT workspace_id,other_id,
    json_object('head',head,'other_head',other_head,'branch',branch,'sensitive',sensitive)
FROM conflicts_between_spaces;

DROP TABLE conflicts_between_spaces;

ALTER TABLE conflicts_between_spaces_new RENAME TO conflicts_between_spaces;
