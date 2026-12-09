-- Each repository's move or removal moves from core's repository_operations,
-- which the migration's Rust reads, into the repositories' operations kind.
-- Core keeps the table, unread, until the floor passes this migration.
SELECT 1;
