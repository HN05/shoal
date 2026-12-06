-- A continuing trigger keeps the space it last started for each subject,
-- and records a run that sent its task to that space's agent as continued.
CREATE TABLE trigger_subjects (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    subject TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name, subject)
);

CREATE TABLE trigger_runs_continued (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('source','manual')),
    outcome TEXT NOT NULL
        CHECK(outcome IN ('started','continued','queued','skipped','duplicate','failed')),
    launch TEXT CHECK (json_valid(launch)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO trigger_runs_continued(id, scope, name, origin, outcome, launch, record)
    SELECT id, scope, name, origin, outcome, launch, record FROM trigger_runs;
-- The new table goes on numbering where the old one stopped, past runs
-- the history dropped.
DELETE FROM sqlite_sequence WHERE name='trigger_runs_continued';
INSERT INTO sqlite_sequence(name, seq)
    SELECT 'trigger_runs_continued', seq FROM sqlite_sequence WHERE name='trigger_runs';
DROP TABLE trigger_runs;
ALTER TABLE trigger_runs_continued RENAME TO trigger_runs;
CREATE INDEX trigger_runs_by_trigger ON trigger_runs(scope, name, id);
