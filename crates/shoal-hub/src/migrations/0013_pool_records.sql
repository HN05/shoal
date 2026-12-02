-- When a task entered the pool, or returned to it, moves into the task's
-- record.
CREATE TABLE hub_pool_record (
    space_id TEXT PRIMARY KEY,
    holder TEXT NOT NULL REFERENCES hub_members(id),
    pinned TEXT REFERENCES hub_members(id),
    claimed_by TEXT REFERENCES hub_members(id),
    claimed_at INTEGER,
    -- Its holder removed it, or cancelled its launch, after another
    -- machine claimed it, which that machine then ends.
    withdrawn INTEGER NOT NULL DEFAULT 0 CHECK(withdrawn IN (0,1)),
    -- Its claimer started it; the row stays until its holder retires its
    -- record, so the holder never starts it too.
    ended INTEGER NOT NULL DEFAULT 0 CHECK(ended IN (0,1)),
    task TEXT NOT NULL CHECK (json_valid(task)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK ((claimed_by IS NULL) = (claimed_at IS NULL))
);
INSERT INTO hub_pool_record(space_id, holder, pinned, claimed_by, claimed_at, withdrawn, ended,
        task, record)
    SELECT space_id, holder, pinned, claimed_by, claimed_at, withdrawn, ended, task,
        json_object('pooled_at', pooled_at)
    FROM hub_pool;
DROP TABLE hub_pool;
ALTER TABLE hub_pool_record RENAME TO hub_pool;
CREATE INDEX hub_pool_claimed_by ON hub_pool(claimed_by);
