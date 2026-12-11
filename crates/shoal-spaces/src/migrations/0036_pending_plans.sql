-- The pending worktrees' plans move into their records, which the
-- migration's Rust appended. Core keeps their column, unread, with its
-- table until the floor passes this migration.
SELECT 1;
