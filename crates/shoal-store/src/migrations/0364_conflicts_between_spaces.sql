-- What the last check of a workspace's branch against another unfinished
-- workspace's covered, the other possibly on another machine: both heads,
-- and a digest of the sensitive patterns it checked. The pair is checked,
-- and reported, once per pair of heads and patterns.
CREATE TABLE conflicts_between_spaces (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    other_id TEXT NOT NULL,
    head TEXT NOT NULL,
    other_head TEXT NOT NULL,
    sensitive TEXT NOT NULL,
    PRIMARY KEY(workspace_id, other_id)
);
