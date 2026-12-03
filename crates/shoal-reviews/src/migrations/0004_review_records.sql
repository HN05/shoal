-- A review keeps in columns its key, workspace, opener, agent, lifecycle,
-- failure and verdict, which its CHECKs and indexes name, beside its
-- target, model and posting. Its commits, times, reviewer, summary,
-- canceller, session and wait for healthy readings move into its record,
-- and a PR's URL returns into its target. The rebuilt table keeps its
-- AUTOINCREMENT sequence.
CREATE TEMP TABLE kept_sequences AS SELECT name, seq FROM sqlite_sequence
    WHERE name='reviews';
PRAGMA legacy_alter_table=ON;

CREATE TABLE reviews_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    -- The JSON target: the workspace, or a PR and whether to post there.
    target TEXT NOT NULL CHECK (json_valid(target)),
    -- Who writes it, and the space that does.
    opener TEXT NOT NULL CHECK(opener IN ('shoal','user','space')),
    opener_id TEXT,
    -- The agent Shoal's reviewer runs.
    agent TEXT,
    -- The JSON model and effort asked for the agent, when any.
    model TEXT CHECK (json_valid(model)),
    state TEXT NOT NULL
        CHECK(state IN ('queued','running','pending','finished','failed','cancelled')),
    failure TEXT CHECK(failure IN ('usage-limit','quota-exhausted','rate-limit',
        'authentication-failed','execution-failed','invalid-output','timed-out',
        'invalid-false-positives','not-submitted')),
    verdict TEXT CHECK(verdict IN ('approve','comment','request_changes')),
    -- The JSON result of posting a PR review.
    posted TEXT CHECK (json_valid(posted)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((state='failed') = (failure IS NOT NULL)),
    CHECK((opener='shoal') = (agent IS NOT NULL)),
    CHECK((opener='shoal') = (opener_id IS NULL)),
    CHECK(opener='shoal' OR state IN ('pending','finished','cancelled'))
);
INSERT INTO reviews_record(id, workspace_id, target, opener, opener_id, agent, model, state,
        failure, verdict, posted, record)
    SELECT id, workspace_id,
        iif(target_url IS NULL, target, json_set(target, '$.url', target_url)),
        opener, opener_id, agent, model, state, failure, verdict, posted,
        json_patch('{}', json_object('created_at', created_at, 'reviewer', reviewer,
            'head', head, 'base', base, 'started_at', started_at, 'ended_at', ended_at,
            'summary', summary, 'cancelled_by', cancelled_by,
            'waits_for_recovery', iif(waits_for_recovery, json('true'), NULL),
            'session', session))
    FROM reviews;
DROP TABLE reviews;
ALTER TABLE reviews_record RENAME TO reviews;
CREATE INDEX reviews_workspace ON reviews(workspace_id, id);
CREATE UNIQUE INDEX reviews_active ON reviews(workspace_id)
    WHERE state IN ('queued','running');
CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, COALESCE(opener_id, ''))
    WHERE state='pending';

PRAGMA legacy_alter_table=OFF;
DELETE FROM sqlite_sequence WHERE name='reviews';
INSERT INTO sqlite_sequence(name, seq) SELECT name, seq FROM kept_sequences;
DROP TABLE kept_sequences;
