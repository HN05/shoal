-- The handoffs, the applied reports and the spaces that reached the
-- journal's bound move into the store's records, which the migration's
-- Rust appended before this drops their tables and the handoffs' trigger.
DROP TABLE agent_handoffs;
DROP TABLE applied_reports;
DROP TABLE journal_bounds;
-- The counter of the daemon base's alerts, whose table moves into records,
-- goes where no table of theirs is left: the daemon base's migration drops
-- the table, and its counter with it, after this.
DELETE FROM sqlite_sequence WHERE name='alerts'
    AND name NOT IN (SELECT name FROM sqlite_schema WHERE type='table');
