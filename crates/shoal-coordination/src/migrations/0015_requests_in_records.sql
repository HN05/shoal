-- Approval requests move into the store's records, which the migration's
-- Rust appended from core's table. Core keeps that table, unread, until
-- the floor passes this migration.
SELECT 1;
