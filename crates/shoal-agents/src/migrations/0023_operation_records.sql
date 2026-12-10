-- The agents' operations move into their operations kind, which the
-- migration's Rust appended before this drops the table.
DROP TABLE agent_operations;
