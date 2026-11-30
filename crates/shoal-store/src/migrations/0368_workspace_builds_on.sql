-- The PR a branch workspace builds on: the fork PR at whose head
-- `shoal branch create` gave a workspace its branch.
ALTER TABLE workspaces ADD COLUMN builds_on INTEGER
    CHECK(builds_on IS NULL OR branch IS NOT NULL);
