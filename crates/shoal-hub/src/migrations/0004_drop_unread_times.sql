-- No code reads when a call entered the outbox or when a takeover was
-- recorded.
ALTER TABLE hub_outbox DROP COLUMN queued_at;
ALTER TABLE hub_takeovers DROP COLUMN taken_at;
