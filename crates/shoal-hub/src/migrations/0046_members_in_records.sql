-- The hub's members move into the store's records, which the migration's
-- Rust appended before this drops their table, which no other table of
-- the hub references any longer.
DROP TABLE hub_members;
