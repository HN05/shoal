-- The schema the migrations of the daemon-base schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-daemon-base -E 'test(a_new_database_takes)'

CREATE TABLE hub_unconfirmed_alerts (number INTEGER PRIMARY KEY);

CREATE TABLE hub_alert_numbering_spares (number INTEGER PRIMARY KEY);

CREATE TABLE claim_subjects (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    PRIMARY KEY (claim, subject)
);

CREATE TABLE "forge_hosts" (
    host TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "hub_alert_numbering" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "run_usage" (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('ci_job','command','seed_build')),
    key TEXT NOT NULL CHECK (json_valid(key)),
    family TEXT CHECK (json_valid(family)),
    ended_at INTEGER NOT NULL,
    whole INTEGER NOT NULL CHECK(whole IN (0,1)),
    oom_killed INTEGER NOT NULL CHECK(oom_killed IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX claim_subjects_by_subject ON claim_subjects(subject);

CREATE INDEX run_usage_runs ON run_usage(repository_id, kind, key, ended_at);

CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);
