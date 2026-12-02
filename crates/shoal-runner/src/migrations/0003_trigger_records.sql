-- What a trigger's state, runs, keys and issue clocks keep beside their
-- keys, lifecycles and launches moves into each row's record.
CREATE TABLE trigger_states_record (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name)
);
INSERT INTO trigger_states_record(scope, name, paused, record)
    SELECT scope, name, paused,
        json_object('created_at', created_at, 'counted_from', counted_from,
            'last_fired_at', last_fired_at)
    FROM trigger_states;
DROP TABLE trigger_states;
ALTER TABLE trigger_states_record RENAME TO trigger_states;

CREATE TABLE trigger_keys_record (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    key TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name, key)
);
INSERT INTO trigger_keys_record(scope, name, key, record)
    SELECT scope, name, key, json_object('expires_at', expires_at) FROM trigger_keys;
DROP TABLE trigger_keys;
ALTER TABLE trigger_keys_record RENAME TO trigger_keys;

CREATE TABLE trigger_issues_record (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name, url)
);
INSERT INTO trigger_issues_record(scope, name, url, record)
    SELECT scope, name, url,
        json_object('unowned_since', unowned_since, 'held_until', held_until)
    FROM trigger_issues;
DROP TABLE trigger_issues;
ALTER TABLE trigger_issues_record RENAME TO trigger_issues;

CREATE TABLE trigger_runs_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('source','manual')),
    outcome TEXT NOT NULL CHECK(outcome IN ('started','queued','skipped','duplicate','failed')),
    launch TEXT CHECK (json_valid(launch)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO trigger_runs_record(id, scope, name, origin, outcome, launch, record)
    SELECT id, scope, name, origin, outcome, launch,
        json_object('at', at, 'reason', reason, 'space_id', space_id,
            'queue_entry', queue_entry, 'issue', issue)
    FROM trigger_runs;
-- The new table goes on numbering where the old one stopped, past runs
-- the history dropped.
DELETE FROM sqlite_sequence WHERE name='trigger_runs_record';
INSERT INTO sqlite_sequence(name, seq)
    SELECT 'trigger_runs_record', seq FROM sqlite_sequence WHERE name='trigger_runs';
DROP TABLE trigger_runs;
ALTER TABLE trigger_runs_record RENAME TO trigger_runs;
CREATE INDEX trigger_runs_by_trigger ON trigger_runs(scope, name, id);
