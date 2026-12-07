-- The runs of each key move into the store's records, which the
-- migration's Rust appended before this drops their table.
DROP TABLE run_usage;
