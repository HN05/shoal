-- The triggers' runtime state moves into the store's records, which the
-- migration's Rust appended before this drops their tables.
DROP TABLE trigger_states;
DROP TABLE trigger_runs;
DROP TABLE trigger_keys;
DROP TABLE trigger_issues;
DROP TABLE trigger_subjects;
DROP TABLE trigger_consumptions;
