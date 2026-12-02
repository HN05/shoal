-- The items whose blocker sections Shoal is yet to write, and whether a
-- change queued one again since its write started.
CREATE TABLE blocker_section_items (
    item TEXT PRIMARY KEY,
    pending INTEGER NOT NULL DEFAULT 1 CHECK(pending IN (0, 1))
);

-- Migration 13 moved blockers into sections that no change queued: queue
-- their assigned issues and the items they name.
INSERT OR IGNORE INTO blocker_section_items(item)
    SELECT json_extract(record, '$.recorded.section.issue') FROM space_blockers
    WHERE json_extract(record, '$.recorded.section.issue') IS NOT NULL
    UNION
    SELECT json_extract(record, '$.target') FROM space_blockers
    WHERE json_extract(record, '$.recorded.section.issue') IS NOT NULL
        AND json_extract(record, '$.kind') IN ('issue', 'pr');
