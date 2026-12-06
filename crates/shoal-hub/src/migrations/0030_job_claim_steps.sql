-- A CI job this machine claimed and queued stays a claim of its own step
-- while it waits here, until admission starts it or the machine gives it
-- back. Widening the step's CHECK takes a rebuild.
CREATE TABLE hub_pool_claims_jobs (
    space_id TEXT PRIMARY KEY,
    step TEXT NOT NULL CHECK(step IN ('claimed','recorded','queued'))
);
INSERT INTO hub_pool_claims_jobs(space_id, step) SELECT space_id, step FROM hub_pool_claims;
DROP TABLE hub_pool_claims;
ALTER TABLE hub_pool_claims_jobs RENAME TO hub_pool_claims;
