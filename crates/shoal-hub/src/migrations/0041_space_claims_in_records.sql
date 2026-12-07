-- The machines' claims of space IDs and the hub's last revision move into
-- the store's records, which the migration's Rust appended before this
-- drops their tables.
DROP TABLE hub_space_claims;
DROP TABLE hub_revisions;
