-- A reviewer's space reads the worktree it works in instead of writing it.
-- The migration's Rust turns each such write access into read access and
-- keeps its hold.
SELECT 1;
