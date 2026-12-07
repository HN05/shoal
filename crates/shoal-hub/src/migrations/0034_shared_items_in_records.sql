-- The hub's copies of the shared items and the copies a machine agreed on
-- move into the store's records, which the migration's Rust appended
-- before this drops their tables.
DROP TABLE hub_shared_items;
DROP TABLE shared_items;
