-- The spaces whose journal reached the bound on a high-volume kind of
-- event, with that kind, and whether the user has heard of it. The write
-- that drops the events records the space, so the user hears of each
-- once, even when the daemon stops before it alerts them.
CREATE TABLE journal_bounds (
    space_id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('agent_state','progress_changed','item_activity')),
    alerted INTEGER NOT NULL CHECK(alerted IN (0,1))
) WITHOUT ROWID;
