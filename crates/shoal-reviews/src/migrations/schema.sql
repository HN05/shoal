-- The schema the migrations of the reviews schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-reviews -E 'test(a_new_database_takes)'

CREATE TABLE "gate_sessions" (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, subject),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "gate_verdicts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "review_reopens" (
    review_id INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(review_id, thread_id)
);

CREATE TABLE "reviews" (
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

CREATE INDEX gate_verdicts_action ON gate_verdicts(space_id, action);

CREATE INDEX reviews_workspace ON reviews(workspace_id, id);

CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, opener_id)
    WHERE state='pending';
