-- Each entry of the agent queue moves into the store's records, which the
-- migration's Rust appended before this runs. Core keeps the table,
-- unwritten, until the floor passes the agents' migration that moves the
-- rows that refer to it.
SELECT 1;
