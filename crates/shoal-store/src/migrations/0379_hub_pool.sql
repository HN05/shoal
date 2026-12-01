-- The tasks that wait unplaced at the hub until a machine claims one. The
-- holder is the machine whose record of the task waits for the claim.
CREATE TABLE hub_pool (
    space_id TEXT PRIMARY KEY,
    holder TEXT NOT NULL REFERENCES hub_members(id),
    pinned TEXT REFERENCES hub_members(id),
    claimed_by TEXT REFERENCES hub_members(id),
    claimed_at INTEGER,
    pooled_at INTEGER NOT NULL,
    -- Its holder removed it, or cancelled its launch, after another
    -- machine claimed it, which that machine then ends.
    withdrawn INTEGER NOT NULL DEFAULT 0 CHECK(withdrawn IN (0,1)),
    task TEXT NOT NULL CHECK (json_valid(task)),
    CHECK ((claimed_by IS NULL) = (claimed_at IS NULL))
);
CREATE INDEX hub_pool_claimed_by ON hub_pool(claimed_by);
