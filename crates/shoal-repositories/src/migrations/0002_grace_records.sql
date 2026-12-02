-- When a contribution's grace period ends moves into its record, beside
-- whether a pass claimed it.
CREATE TABLE contribution_grace_record (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO contribution_grace_record(repository_id,claimed,record)
    SELECT repository_id,claimed,json_object('cleanup_at',cleanup_at) FROM contribution_grace;
DROP TABLE contribution_grace;
ALTER TABLE contribution_grace_record RENAME TO contribution_grace;
