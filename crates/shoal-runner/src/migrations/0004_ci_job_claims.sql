-- What core handed over of a claimed job's row takes the key of its core
-- row, goes with it, and keeps its values in a record.
CREATE TABLE ci_job_claims_keyed (
    id TEXT PRIMARY KEY REFERENCES ci_jobs(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO ci_job_claims_keyed(id,record)
    SELECT id, json_object(
        'job', json(job),
        'handle', handle,
        'started_at', started_at,
        'launched_at', launched_at,
        'execution_id', execution_id,
        'runner_id', runner_id,
        'peak_memory', peak_memory,
        'usage_recorded', json(CASE WHEN usage_recorded THEN 'true' ELSE 'false' END),
        'cut_short', json(CASE WHEN cut_short THEN 'true' ELSE 'false' END),
        'oom_killed', json(CASE WHEN oom_killed THEN 'true' ELSE 'false' END),
        'taken', json(CASE WHEN taken THEN 'true' ELSE 'false' END))
    FROM ci_job_claims;
DROP TABLE ci_job_claims;
ALTER TABLE ci_job_claims_keyed RENAME TO ci_job_claims;
