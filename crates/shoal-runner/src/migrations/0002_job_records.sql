-- What a stopped job and a repository's runner keep beside their keys
-- moves into each row's record.
CREATE TABLE ci_job_reruns_record (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(run_url, job_id)
);
INSERT INTO ci_job_reruns_record(run_url, job_id, repository_id, record)
    SELECT run_url, job_id, repository_id,
        json_object('name', job_name, 'stopped_at', stopped_at, 'cut_off_by', cut_off_by)
    FROM ci_job_reruns;
DROP TABLE ci_job_reruns;
ALTER TABLE ci_job_reruns_record RENAME TO ci_job_reruns;

CREATE TABLE runners_record (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO runners_record(repository_id, record)
    SELECT repository_id,
        json_object('forge_repository', forge_repository, 'runner',
            CASE WHEN forge_id IS NULL THEN NULL
                ELSE json_object('id', forge_id, 'uuid', uuid, 'token', token) END)
    FROM runners;
DROP TABLE runners;
ALTER TABLE runners_record RENAME TO runners;
