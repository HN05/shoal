-- Each space's reported turn state and its turn retry move into the
-- store's records, which the migration's Rust appended before this drops
-- the state's triggers; the kind journals its changes in their place. Core
-- keeps both tables, unwritten, until the floor passes the agents'
-- migration that moves the rows that refer to them.
DROP TRIGGER space_agent_state_set;
DROP TRIGGER space_agent_state_changed;
DROP TRIGGER space_agent_state_cleared;
