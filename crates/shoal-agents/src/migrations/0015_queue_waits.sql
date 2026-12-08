-- What held each queue entry back until admission started it, by when it
-- started, which retention reads.
CREATE TABLE queue_waits (
    started_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX queue_waits_started ON queue_waits(started_at);
