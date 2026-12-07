-- When each machine was there and the settings machines fetched from
-- others' commands move into the store's records, which the migration's
-- Rust appended before this drops their tables.
DROP TABLE hub_presence;
DROP TABLE hub_value_fetches;
