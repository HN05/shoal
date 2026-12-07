-- The escalated threads, the forwarded requests' nonces, the known tree and
-- the kept CI jobs move into the store's records, which the migration's
-- Rust appended before this drops their tables.
DROP TABLE hub_escalated_threads;
DROP TABLE hub_forward_nonces;
DROP TABLE hub_known_tree;
DROP TABLE hub_ci_job_reruns;
