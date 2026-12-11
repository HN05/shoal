-- The waits of the entries admission started move into the store's
-- records, which the migration's Rust appended before this drops their
-- table.
DROP TABLE queue_waits;
