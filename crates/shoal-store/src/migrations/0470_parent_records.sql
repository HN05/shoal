-- Each space's link to a parent besides space 0 moves into the store's
-- records, which the migration's Rust appended before this drops the table.
-- A space without a link is top-level.
DROP TABLE space_parents;
