-- The jobs the runner claimed move into the store's records, which the
-- migration's Rust appended before this drops the runner's table. Core
-- keeps its ci_jobs table, unread, until the floor passes this migration.
DROP TABLE ci_job_claims;
