-- Each claim's state and subjects move into the store's records, which the
-- migration's Rust appended before this drops their tables. Core keeps its
-- claims table, which no code reads, until the floor passes this migration.
DROP TABLE claim_subjects;
DROP TABLE claim_states;
