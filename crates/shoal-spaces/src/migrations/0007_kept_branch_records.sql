-- The commit removal kept a branch at, and when, move into its record,
-- beside the repository and branch.
CREATE TABLE kept_branches_new (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    branch TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(repository_id, branch)
);

INSERT INTO kept_branches_new(repository_id,branch,record)
SELECT repository_id,branch,json_object('head',head,'kept_at',kept_at)
FROM kept_branches;

DROP TABLE kept_branches;

ALTER TABLE kept_branches_new RENAME TO kept_branches;
