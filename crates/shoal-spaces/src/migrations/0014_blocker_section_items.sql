-- The items whose blocker sections Shoal is yet to write, and whether a
-- change queued one again since its write started.
CREATE TABLE blocker_section_items (
    item TEXT PRIMARY KEY,
    pending INTEGER NOT NULL DEFAULT 1 CHECK(pending IN (0, 1))
);
