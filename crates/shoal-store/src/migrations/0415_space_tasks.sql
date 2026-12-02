-- A space recorded for a task the daemon runs, such as a waiting seed
-- build, names that task. Such a space has no worktree and no agent.
ALTER TABLE spaces ADD COLUMN task TEXT CHECK(task IN ('seed_build'));
