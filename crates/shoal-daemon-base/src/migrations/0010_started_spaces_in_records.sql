-- The spaces an agent started in move into the store's records, which the
-- migration's Rust appended before this drops their table.
DROP TABLE started_spaces;
