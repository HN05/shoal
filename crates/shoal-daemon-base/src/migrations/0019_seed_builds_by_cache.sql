-- Each cache's warming keeps its own runs, so the migration's Rust removes
-- the runs of the seed build that warmed a repository as a whole. The
-- estimates of each cache's warming start again from its first run.
SELECT 1;
