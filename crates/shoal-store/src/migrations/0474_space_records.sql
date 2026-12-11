-- Each space and each workspace moves into the store's records, which the
-- migration's Rust appended at each space's creation. Core keeps both
-- tables, unread, until the floor passes this migration.
SELECT 1;
