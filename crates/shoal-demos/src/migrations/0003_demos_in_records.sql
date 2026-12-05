-- The demos, their starts and their viewers move into the store's records,
-- which the migration's Rust appended before this drops their tables. Core
-- keeps its demos table, which the Rust reads, until the floor passes this
-- migration.
DROP TABLE demo_viewers;
DROP TABLE demo_launches;
DROP TABLE demo_starts;
