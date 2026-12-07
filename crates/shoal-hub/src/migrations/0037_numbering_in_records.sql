-- How this machine numbers its spaces from the hub's sequence, its spare
-- and spent numbers and the numbers kept for its imports move into the
-- store's records, which the migration's Rust appended before this drops
-- their tables.
DROP TABLE hub_numbering;
DROP TABLE hub_numbering_spares;
DROP TABLE hub_numbering_spent;
DROP TABLE hub_kept_numbers;
