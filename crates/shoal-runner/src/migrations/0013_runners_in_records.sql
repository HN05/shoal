-- Each repository's runner registration moves into the store's records,
-- which the migration's Rust appended before this drops their table.
DROP TABLE runners;
