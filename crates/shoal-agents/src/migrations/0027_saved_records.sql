-- What the agents schema keeps of stopped work moves into the store's
-- records, which the migration's Rust appended before this drops the
-- tables.
DROP TABLE saved_work;
DROP TABLE agent_sessions;
