-- What the agents schema keeps of the machine and its repositories moves
-- into the store's records, which the migration's Rust appended before
-- this drops their tables.
DROP TABLE machine_pause;
DROP TABLE machine_caffeine;
DROP TABLE started_launches;
DROP TABLE session_cleanup;
DROP TABLE repository_agent_environments;
