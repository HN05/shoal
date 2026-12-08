-- The counters of coordination's posts and code references, whose tables
-- moved into records, go where no table of theirs is left: coordination's
-- migration reads them before it drops its tables.
DELETE FROM sqlite_sequence WHERE name IN ('thread_code','thread_posts')
    AND name NOT IN (SELECT name FROM sqlite_schema WHERE type='table');
