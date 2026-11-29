-- The heads at which a workspace's branch was last checked against another
-- unfinished workspace's, which may run on another machine: the pair is
-- checked, and reported, once per pair of heads.
CREATE TABLE conflicts_between_spaces (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    other_id TEXT NOT NULL,
    head TEXT NOT NULL,
    other_head TEXT NOT NULL,
    PRIMARY KEY(workspace_id, other_id)
);
