-- What the agents schema keeps of each space's turns moves into the
-- store's records, which the migration's Rust appended before this drops
-- the tables.
DROP TABLE agent_states;
DROP TABLE turn_retries;
DROP TABLE space_turns;
