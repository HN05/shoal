-- A machine holds a slot of its queue for a pooled start its admission
-- picked while it bids for the start, so a claim begins at `bidding` and
-- records the repository whose limit that slot counts toward. Widening the
-- step's CHECK takes a rebuild.
CREATE TABLE hub_pool_claims_bids (
    space_id TEXT PRIMARY KEY,
    step TEXT NOT NULL CHECK(step IN ('bidding','claimed','recorded','queued')),
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE
);
INSERT INTO hub_pool_claims_bids(space_id, step) SELECT space_id, step FROM hub_pool_claims;
DROP TABLE hub_pool_claims;
ALTER TABLE hub_pool_claims_bids RENAME TO hub_pool_claims;
