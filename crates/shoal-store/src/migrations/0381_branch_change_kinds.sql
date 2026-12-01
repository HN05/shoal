-- What a branch intent changes: a rename, a new branch for a workspace at a
-- commit or one that pushes to a fork PR's head. A workspace at a commit
-- with an intent was getting a new branch. The migration's fill then has each
-- PR proposal name the workspace branch it comes from.
ALTER TABLE workspace_renames ADD COLUMN kind TEXT NOT NULL DEFAULT 'rename'
    CHECK(kind IN ('rename','create','pull_head'));
UPDATE workspace_renames SET kind='create'
    WHERE workspace_id IN (SELECT id FROM workspaces WHERE start_commit IS NOT NULL);
