-- The removed spaces move into their records, which the migration's Rust
-- appended. Core keeps their table, unread, until the floor passes this
-- migration; the spaces schema moves what else their rows keep.
SELECT 1;
