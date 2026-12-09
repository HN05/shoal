-- The jobs Shoal stopped to rerun move into the store's records, which
-- the migration's Rust appended before this drops their table.
DROP TABLE ci_job_reruns;
