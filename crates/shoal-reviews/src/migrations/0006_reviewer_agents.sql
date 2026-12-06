-- A reviewer is an agent in a space of its own, which writes its review as
-- the user or a space does: a review is pending until its writer submits
-- or cancels it. The one-shot reviewer's reviews go, and their findings
-- stay as threads; their failures, models and answered posts go with them.
-- A space writes as itself and the user as space 0. The rebuilt table
-- keeps its AUTOINCREMENT sequence.
DELETE FROM review_reopens WHERE review_id IN (SELECT id FROM reviews WHERE opener='shoal');
DROP TABLE review_answered_posts;
CREATE TEMP TABLE kept_sequences AS SELECT name, seq FROM sqlite_sequence
    WHERE name='reviews';
PRAGMA legacy_alter_table=ON;

CREATE TABLE reviews_by_agents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    -- The JSON target: the workspace, or a PR and whether to post there.
    target TEXT NOT NULL CHECK (json_valid(target)),
    -- Who writes it: a reviewer, the user or a space, and the space that
    -- does, space 0 for the user.
    opener TEXT NOT NULL CHECK(opener IN ('reviewer','user','space')),
    opener_id TEXT NOT NULL,
    -- The reviewer's agent.
    agent TEXT,
    state TEXT NOT NULL CHECK(state IN ('pending','finished','cancelled')),
    verdict TEXT CHECK(verdict IN ('approve','comment','request_changes')),
    -- The JSON result of posting a PR review.
    posted TEXT CHECK (json_valid(posted)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((opener='reviewer') = (agent IS NOT NULL))
);
INSERT INTO reviews_by_agents(id, workspace_id, target, opener, opener_id, agent, state,
        verdict, posted, record)
    SELECT id, workspace_id, target, opener, opener_id, NULL, state, verdict, posted, record
    FROM reviews WHERE opener<>'shoal';
DROP TABLE reviews;
ALTER TABLE reviews_by_agents RENAME TO reviews;
CREATE INDEX reviews_workspace ON reviews(workspace_id, id);
CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, opener_id)
    WHERE state='pending';

PRAGMA legacy_alter_table=OFF;
DELETE FROM sqlite_sequence WHERE name='reviews';
INSERT INTO sqlite_sequence(name, seq) SELECT name, seq FROM kept_sequences;
DROP TABLE kept_sequences;
