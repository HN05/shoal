-- A claimed job keeps in core only what other schemas read: its key, its
-- repository and its workspace. The rest of its row becomes ci_job_claims,
-- which the runner schema takes over.
PRAGMA legacy_alter_table=ON;

ALTER TABLE ci_jobs RENAME TO ci_job_claims;
CREATE TABLE ci_jobs (
    id TEXT PRIMARY KEY,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL UNIQUE REFERENCES workspaces(id) ON DELETE CASCADE
);
INSERT INTO ci_jobs(id,repository_id,workspace_id)
    SELECT id,repository_id,workspace_id FROM ci_job_claims;

PRAGMA legacy_alter_table=OFF;
