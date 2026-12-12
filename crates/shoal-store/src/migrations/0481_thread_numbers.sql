-- Each thread's number moves into the store's records, which the
-- migration's Rust appended. Core keeps the table, unread, until the floor
-- passes this migration.
SELECT 1;
