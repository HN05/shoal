-- The stopped agents and last sessions a space saved, one row for each file
-- under the state directory that keeps one, so a read of the store lists
-- them. The files keep what a restore reads; the daemon fills this table
-- from them at startup.
CREATE TABLE saved_agents (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    execution_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('stopped','last_session')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, execution_id, kind)
);
