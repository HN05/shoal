-- Each contribution's grace period moves into the store's records, which
-- the migration's Rust appended before this drops the table.
DROP TABLE contribution_grace;
