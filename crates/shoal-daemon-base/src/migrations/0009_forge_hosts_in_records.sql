-- The hosts' forges move into the store's records, which the migration's
-- Rust appended before this drops their table.
DROP TABLE forge_hosts;
