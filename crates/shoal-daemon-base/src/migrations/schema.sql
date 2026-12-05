-- The schema the migrations of the daemon-base schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-daemon-base -E 'test(a_new_database_takes)'

CREATE TABLE hub_unconfirmed_alerts (number INTEGER PRIMARY KEY);

CREATE TABLE alert_attachments (
    alert_id INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE ON UPDATE CASCADE,
    position INTEGER NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY(alert_id, position)
);

CREATE TABLE hub_alert_numbering_spares (number INTEGER PRIMARY KEY);

CREATE TABLE claim_subjects (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    PRIMARY KEY (claim, subject)
);

CREATE TABLE claim_states (
    id INTEGER PRIMARY KEY REFERENCES claims(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK(mode IN ('shared', 'exclusive')),
    record TEXT NOT NULL CHECK (json_valid(record))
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

CREATE TABLE "alerts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    seq INTEGER,
    created_at INTEGER NOT NULL,
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    recipient_id TEXT NOT NULL,
    space_id TEXT,
    wakes INTEGER NOT NULL DEFAULT 1 CHECK(wakes IN (0,1)),
    for_user INTEGER NOT NULL DEFAULT 0 CHECK(for_user IN (0,1)),
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)),
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK(sender <> 'space' OR space_id IS NOT NULL),
    FOREIGN KEY(recipient_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "alert_sequence" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE started_spaces (space_id TEXT PRIMARY KEY) WITHOUT ROWID;

CREATE TABLE alert_deliveries (
    delivery TEXT PRIMARY KEY,
    alert_id INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE ON UPDATE CASCADE
) WITHOUT ROWID;

CREATE INDEX alert_attachments_path ON alert_attachments(path);

CREATE INDEX claim_subjects_by_subject ON claim_subjects(subject);

CREATE INDEX run_usage_runs ON run_usage(repository_id, kind, key, ended_at);

CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);

CREATE INDEX alerts_unread ON alerts(recipient_id, read, id);

CREATE UNIQUE INDEX alerts_by_seq ON alerts(seq);

CREATE INDEX alerts_created ON alerts(recipient_id, created_at);

CREATE INDEX alert_deliveries_alert ON alert_deliveries(alert_id);

INSERT INTO "alert_sequence" VALUES (1, '{"last":0}');
