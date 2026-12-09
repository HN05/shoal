-- A space reaches a worktree through its access to it, which the
-- migration's Rust appended: each space writes and holds its own worktree,
-- and each space that read another's has read access to it.
SELECT 1;
