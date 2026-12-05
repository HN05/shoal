-- The entries and the latest revision move into the store's records, which
-- the migration's Rust appended before this drops their tables.
DROP TABLE app_entries;
DROP TABLE app_revisions;
