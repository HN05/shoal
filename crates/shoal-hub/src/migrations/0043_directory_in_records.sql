-- The directory's listed spaces, their copies, the removed spaces machines
-- keep, the numbers the hub keeps and those machines reserve move into
-- the store's records, which the migration's Rust appended before this
-- drops their tables.
DROP TABLE hub_spaces;
DROP TABLE hub_space_copies;
DROP TABLE hub_kept_removed;
DROP TABLE hub_numbers;
DROP TABLE hub_reserved_numbers;
