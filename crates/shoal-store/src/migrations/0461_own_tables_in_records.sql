-- The handoffs, the applied reports and the spaces that reached the
-- journal's bound move into the store's records, which the migration's
-- Rust appended before this drops their tables and the handoffs' trigger.
DROP TABLE agent_handoffs;
DROP TABLE applied_reports;
DROP TABLE journal_bounds;
