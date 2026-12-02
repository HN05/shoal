-- The branch a workspace's branch change moves to goes into its record,
-- beside the workspace and the kind a CHECK names.
CREATE TABLE workspace_renames_new (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('rename','create','pull_head')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

INSERT INTO workspace_renames_new(workspace_id,kind,record)
SELECT workspace_id,kind,json_object('branch',branch) FROM workspace_renames;

DROP TABLE workspace_renames;

ALTER TABLE workspace_renames_new RENAME TO workspace_renames;
