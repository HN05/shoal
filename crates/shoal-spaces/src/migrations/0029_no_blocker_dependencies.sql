-- Space blockers write no dependency, so the migration's Rust removes the
-- dependency writes and removals Shoal had queued for them. The
-- dependencies Shoal wrote stay on the forge.
SELECT 1;
