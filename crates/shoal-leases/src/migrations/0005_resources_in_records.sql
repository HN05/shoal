-- The resource pools and leases move into the store's records, which the
-- migration's Rust appended from core's tables and this schema's checkouts
-- of repository leases. Core keeps its tables, unread, until the floor
-- passes this migration.
DROP TABLE repository_resource_leases;
