-- What a forge host answered, the highest numbers of the hub's alert
-- sequence and what a run used move into each row's record, beside the
-- columns a key, a CHECK or an index names.
CREATE TABLE forge_hosts_record (
    host TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO forge_hosts_record(host, record)
    SELECT host, json_object('kind', kind, 'scheme', scheme) FROM forge_hosts;
DROP TABLE forge_hosts;
ALTER TABLE forge_hosts_record RENAME TO forge_hosts;

CREATE TABLE hub_alert_numbering_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_alert_numbering_record(id, record)
    SELECT id, json_object('taken', taken, 'seen', seen) FROM hub_alert_numbering;
DROP TABLE hub_alert_numbering;
ALTER TABLE hub_alert_numbering_record RENAME TO hub_alert_numbering;

CREATE TABLE run_usage_record (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('ci_job','command','seed_build')),
    key TEXT NOT NULL CHECK (json_valid(key)),
    family TEXT CHECK (json_valid(family)),
    ended_at INTEGER NOT NULL,
    whole INTEGER NOT NULL CHECK(whole IN (0,1)),
    oom_killed INTEGER NOT NULL CHECK(oom_killed IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO run_usage_record(rowid, repository_id, kind, key, family, ended_at, whole, oom_killed,
        record)
    SELECT rowid, repository_id, kind, key, family, ended_at, whole, oom_killed,
        json_object('peak_memory', peak_memory, 'duration', duration)
    FROM run_usage;
DROP TABLE run_usage;
ALTER TABLE run_usage_record RENAME TO run_usage;
CREATE INDEX run_usage_runs ON run_usage(repository_id, kind, key, ended_at);
CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);
