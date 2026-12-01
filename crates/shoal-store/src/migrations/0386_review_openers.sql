-- A review the user writes names space 0, which stands for them, as the
-- space that opened it, so only Shoal's reviews name no space. The check
-- that ties the two columns changes with that, which takes a rebuild.
PRAGMA legacy_alter_table=ON;

CREATE TABLE reviews_opener (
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
    reviewer TEXT,
    state TEXT NOT NULL
        CHECK(state IN ('queued','running','pending','finished','failed','cancelled')),
    failure TEXT CHECK(failure IN ('usage-limit','quota-exhausted','rate-limit',
        'authentication-failed','execution-failed','invalid-output','timed-out',
        'invalid-false-positives','not-submitted')),
    head TEXT,
    base TEXT,
    created_at INTEGER NOT NULL,
    started_at INTEGER,
    ended_at INTEGER,
    summary TEXT,
    verdict TEXT CHECK(verdict IN ('approve','comment','request_changes')),
    -- The JSON result of posting a PR review.
    posted TEXT CHECK (json_valid(posted)),
    -- The workspace whose process cancelled the review, whose agents are
    -- not told about it.
    cancelled_by TEXT,
    -- Whether protection stopped its run, so it waits for healthy readings
    -- before it runs again, through a daemon restart too.
    waits_for_recovery INTEGER NOT NULL DEFAULT 0,
    session TEXT,
    target_url TEXT,
    CHECK((state='failed') = (failure IS NOT NULL)),
    CHECK((opener='shoal') = (agent IS NOT NULL)),
    CHECK((opener='shoal') = (opener_id IS NULL)),
    CHECK(opener='shoal' OR state IN ('pending','finished','cancelled'))
);
INSERT INTO reviews_opener(id,workspace_id,target,opener,opener_id,agent,model,reviewer,state,
        failure,head,base,created_at,started_at,ended_at,summary,verdict,posted,cancelled_by,
        waits_for_recovery,session,target_url)
    SELECT id,workspace_id,target,opener,iif(opener='user','00000000-0000-0000-0000-000000000000',opener_id),
            agent,model,reviewer,state,failure,head,base,created_at,started_at,ended_at,summary,
            verdict,posted,cancelled_by,waits_for_recovery,session,target_url
        FROM reviews;
DELETE FROM sqlite_sequence WHERE name='reviews_opener';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'reviews_opener', seq FROM sqlite_sequence WHERE name='reviews';
DROP TABLE reviews;
ALTER TABLE reviews_opener RENAME TO reviews;
CREATE INDEX reviews_workspace ON reviews(workspace_id, id);
CREATE UNIQUE INDEX reviews_active ON reviews(workspace_id)
    WHERE state IN ('queued','running');
CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, COALESCE(opener_id, ''))
    WHERE state='pending';

PRAGMA legacy_alter_table=OFF;
