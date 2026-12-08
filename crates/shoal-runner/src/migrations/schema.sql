-- The schema the migrations of the runner schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-runner -E 'test(a_new_database_takes)'

CREATE TABLE ci_passed_jobs (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    handle TEXT NOT NULL,
    PRIMARY KEY(repository_id, handle)
);

CREATE TABLE "ci_job_reruns" (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(run_url, job_id)
);

CREATE TABLE "runners" (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "ci_job_claims" (
    id TEXT PRIMARY KEY REFERENCES ci_jobs(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

