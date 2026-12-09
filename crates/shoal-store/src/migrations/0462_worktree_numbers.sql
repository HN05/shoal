-- A worktree has a number of its own, which no longer comes from the space
-- that owns it. Each worktree takes the numbers from 1 in the order the
-- rows were recorded.
ALTER TABLE workspaces ADD COLUMN worktree_number INTEGER;
UPDATE workspaces SET worktree_number =
    (SELECT COUNT(*) FROM workspaces earlier WHERE earlier.rowid <= workspaces.rowid);
CREATE UNIQUE INDEX workspaces_worktree_number ON workspaces(worktree_number);
