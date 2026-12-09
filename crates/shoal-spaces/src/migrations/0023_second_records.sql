-- These tables move into the store's records, which the migration's Rust
-- appended before this drops them.
DROP TABLE space_blockers;
DROP TABLE space_progress;
DROP TABLE waiting_preparations;
DROP TABLE removed_space_operations;
DROP TABLE merges;
