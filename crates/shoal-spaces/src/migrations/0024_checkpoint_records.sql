-- The checkpoints move into the store's records, which the migration's Rust
-- appended before this drops their table, the spaces schema's last.
DROP TABLE checkpoints;
