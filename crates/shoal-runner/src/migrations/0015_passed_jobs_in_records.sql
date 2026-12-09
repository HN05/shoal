-- The jobs the runner left to other runners move into the store's
-- records, which the migration's Rust appended before this drops their
-- table.
DROP TABLE ci_passed_jobs;
