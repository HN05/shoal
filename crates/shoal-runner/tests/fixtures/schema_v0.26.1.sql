-- The schema Shoal v0.26.1, the store's floor, wrote, which every migration
-- of the schema starts from:
-- `git show v0.26.1:crates/shoal-runner/src/migrations/schema.sql`.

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

CREATE TABLE "trigger_states" (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name)
);

CREATE TABLE "trigger_keys" (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    key TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name, key)
);

CREATE TABLE "trigger_issues" (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name, url)
);

CREATE TABLE "trigger_runs" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('source','manual')),
    outcome TEXT NOT NULL CHECK(outcome IN ('started','queued','skipped','duplicate','failed')),
    launch TEXT CHECK (json_valid(launch)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "ci_job_claims" (
    id TEXT PRIMARY KEY REFERENCES ci_jobs(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX trigger_runs_by_trigger ON trigger_runs(scope, name, id);
