-- The schema the migrations of the reviews schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-reviews -E 'test(a_new_database_takes)'

CREATE TABLE review_reopens (
    review_id INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE, reason TEXT,
    PRIMARY KEY(review_id, thread_id)
);

CREATE TABLE "gate_sessions" (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    agent TEXT NOT NULL,
    -- The JSON rules the session's opening gave it.
    rules TEXT NOT NULL CHECK (json_valid(rules)),
    session TEXT NOT NULL,
    seen TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(space_id, subject),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "gate_verdicts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    reason TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE review_answered_posts (
    post_id INTEGER PRIMARY KEY,
    thread_id INTEGER NOT NULL
);

CREATE TABLE "reviews" (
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

CREATE INDEX gate_verdicts_action ON gate_verdicts(space_id, action);

CREATE INDEX reviews_workspace ON reviews(workspace_id, id);

CREATE UNIQUE INDEX reviews_active ON reviews(workspace_id)
    WHERE state IN ('queued','running');

CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, COALESCE(opener_id, ''))
    WHERE state='pending';
