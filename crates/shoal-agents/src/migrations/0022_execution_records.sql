-- What the agents schema keeps of each execution moves into the store's
-- records, which the migration's Rust appended before this drops the
-- tables.
DROP TABLE execution_registrations;
DROP TABLE execution_stop_requests;
DROP TABLE agent_stops;
DROP TABLE execution_subagents;
DROP TABLE execution_subagent_requests;
DROP TABLE execution_upstream_resets;
DROP TABLE execution_unretried_turns;
