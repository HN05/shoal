-- The schema the migrations of the runner schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-runner -E 'test(a_new_database_takes)'

CREATE TABLE ci_passed_jobs (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    handle TEXT NOT NULL,
    PRIMARY KEY(repository_id, handle)
);

CREATE TABLE "runners" (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    forge_repository TEXT NOT NULL,
    forge_id INTEGER,
    uuid TEXT,
    token TEXT,
    CHECK((forge_id IS NULL) = (uuid IS NULL) AND (uuid IS NULL) = (token IS NULL))
);

CREATE TABLE trigger_states (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
    created_at INTEGER NOT NULL,
    counted_from INTEGER NOT NULL,
    last_fired_at INTEGER,
    PRIMARY KEY(scope, name)
);

CREATE TABLE trigger_keys (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    key TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY(scope, name, key)
);

CREATE TABLE ci_job_reruns (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    job_name TEXT NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    stopped_at INTEGER NOT NULL, cut_off_by TEXT,
    PRIMARY KEY(run_url, job_id)
);

CREATE TABLE "trigger_runs" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    at INTEGER NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('source','manual')),
    outcome TEXT NOT NULL CHECK(outcome IN ('started','queued','skipped','duplicate','failed')),
    reason TEXT,
    space_id TEXT,
    queue_entry TEXT,
    launch TEXT CHECK (json_valid(launch))
, issue TEXT);

CREATE TABLE trigger_issues (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    unowned_since INTEGER NOT NULL,
    held_until INTEGER,
    PRIMARY KEY(scope, name, url)
);

CREATE INDEX trigger_runs_by_trigger ON trigger_runs(scope, name, id);
