-- The demos, their starts and their viewers move into the store's records,
-- which the migration's Rust appended before this drops their tables.
DROP TABLE demo_viewers;
DROP TABLE demo_launches;
DROP TABLE demo_starts;
DROP TABLE demos;
