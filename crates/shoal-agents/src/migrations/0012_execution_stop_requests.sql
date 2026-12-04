-- The stop the daemon asked of an execution is recorded beside it, with
-- its stopping phase, instead of only in the daemon's memory.
CREATE TABLE execution_stop_requests (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
