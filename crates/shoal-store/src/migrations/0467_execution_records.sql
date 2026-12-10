-- Each execution moves into the store's records, which the migration's Rust
-- appended before this runs. Core keeps the executions table, unwritten,
-- until the floor passes the migrations of the schemas whose rows refer to
-- it.
SELECT 1;
