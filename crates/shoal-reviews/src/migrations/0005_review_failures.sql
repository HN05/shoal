-- A review no longer fails for its repository's false positives, which
-- Shoal no longer keeps. One that did counts as a reviewer that could not
-- run. The rebuilt table keeps its AUTOINCREMENT sequence.
CREATE TEMP TABLE kept_sequences AS SELECT name, seq FROM sqlite_sequence
    WHERE name='reviews';
PRAGMA legacy_alter_table=ON;

CREATE TABLE reviews_failures (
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
        'not-submitted')),
    verdict TEXT CHECK(verdict IN ('approve','comment','request_changes')),
    -- The JSON result of posting a PR review.
    posted TEXT CHECK (json_valid(posted)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((state='failed') = (failure IS NOT NULL)),
    CHECK((opener='shoal') = (agent IS NOT NULL)),
    CHECK((opener='shoal') = (opener_id IS NULL)),
    CHECK(opener='shoal' OR state IN ('pending','finished','cancelled'))
);
INSERT INTO reviews_failures(id, workspace_id, target, opener, opener_id, agent, model, state,
        failure, verdict, posted, record)
    SELECT id, workspace_id, target, opener, opener_id, agent, model, state,
        iif(failure='invalid-false-positives', 'execution-failed', failure),
        verdict, posted, record
    FROM reviews;
DROP TABLE reviews;
ALTER TABLE reviews_failures RENAME TO reviews;
CREATE INDEX reviews_workspace ON reviews(workspace_id, id);
CREATE UNIQUE INDEX reviews_active ON reviews(workspace_id)
    WHERE state IN ('queued','running');
CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, COALESCE(opener_id, ''))
    WHERE state='pending';

PRAGMA legacy_alter_table=OFF;
DELETE FROM sqlite_sequence WHERE name='reviews';
INSERT INTO sqlite_sequence(name, seq) SELECT name, seq FROM kept_sequences;
DROP TABLE kept_sequences;
