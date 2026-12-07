-- The hub's and a machine's operations move into the store's records,
-- which the migration's Rust appended with each table's last ID before
-- this drops the tables.
DROP TABLE hub_member_operations;
DROP TABLE hub_directory_operations;
DROP TABLE hub_machine_operations;
