-- The calls a machine's outbox keeps for the hub move into the store's
-- records, which the migration's Rust appended before this drops the
-- table.
DROP TABLE hub_outbox;
