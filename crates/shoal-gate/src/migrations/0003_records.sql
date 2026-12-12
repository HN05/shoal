-- The gate's sessions and verdicts move into the store's records, which the
-- migration's Rust appended before this drops their tables.
DROP TABLE gate_subject_sessions;
DROP TABLE gate_action_verdicts;
