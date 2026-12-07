-- The pool's tasks, receipts, claims and jobs move into the store's
-- records, which the migration's Rust appended before this drops their
-- tables.
DROP TABLE hub_pool_jobs;
DROP TABLE hub_pool_gone_jobs;
DROP TABLE hub_pool_receipts;
DROP TABLE hub_pool_claims;
DROP TABLE hub_pool;
