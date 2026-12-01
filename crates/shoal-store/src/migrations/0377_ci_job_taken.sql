-- Whether the forge said this machine's runner took a job claimed by
-- handle, which decides whether its runner is stopped as untaken and
-- whether its usage counts as a run of its job.
ALTER TABLE ci_jobs ADD COLUMN taken INTEGER NOT NULL DEFAULT 0 CHECK(taken IN (0,1));
