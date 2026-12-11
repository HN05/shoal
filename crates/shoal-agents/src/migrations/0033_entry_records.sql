-- The start each queue entry makes moves into the store's records, which
-- the migration's Rust appended before this drops their table.
DROP TABLE queue_entries;
