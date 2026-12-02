-- Checkpoints grow with each workspace's history, and their cleanup finds
-- a repository's expired ones by time.
CREATE INDEX checkpoints_expiry ON checkpoints(repository_id, expires_at);
