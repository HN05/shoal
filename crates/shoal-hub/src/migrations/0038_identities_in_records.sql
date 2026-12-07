-- The hub's key pair and this machine's membership move into the store's
-- records, which the migration's Rust appended before this drops their
-- tables.
DROP TABLE hub_identity;
DROP TABLE hub_membership;
