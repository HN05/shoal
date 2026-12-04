-- An unplaced start's pool row is its only record until a machine claims
-- it, so the holder, pin, withdrawal and end of the holder's copy go, with
-- the step journal that kept the copies in step. The rows go too: each
-- holder runs its copy's start, as one whose pooling never reached the hub.
DROP TABLE hub_pool;
CREATE TABLE hub_pool (
    space_id TEXT PRIMARY KEY,
    -- The space's number, which the pool holds from the hub's sequence.
    number INTEGER NOT NULL UNIQUE,
    -- The machine that claimed it and has yet to confirm that it recorded
    -- the space.
    granted_to TEXT REFERENCES hub_members(id),
    granted_at INTEGER,
    task TEXT NOT NULL CHECK (json_valid(task)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK ((granted_to IS NULL) = (granted_at IS NULL))
);
CREATE INDEX hub_pool_granted_to ON hub_pool(granted_to);
DROP TABLE hub_pool_steps;

-- The pooled starts this machine claimed, until their grant settles: a
-- crash that cut the recording off records the start again.
CREATE TABLE hub_pool_claims (
    space_id TEXT PRIMARY KEY,
    step TEXT NOT NULL CHECK(step IN ('claimed','recorded'))
);

-- The tasks each machine sent the pool, until it says it sends them no
-- more, so a send it retries after a lost answer adds nothing, even once a
-- cancel or a claim took the task out of the pool.
CREATE TABLE hub_pool_receipts (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    PRIMARY KEY(space_id, member_id)
);

-- The numbers this machine spent on starts it sent to the hub's pool,
-- which no space here and no spare a report's answer brings takes again.
CREATE TABLE hub_numbering_spent (number INTEGER PRIMARY KEY);
