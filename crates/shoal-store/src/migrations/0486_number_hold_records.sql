-- The numbers that requests hold move into the store's records, which the
-- migration's Rust appended before this drops their table and the view
-- that read it with the spaces' numbers.
DROP VIEW space_numbers;
DROP TABLE space_number_holds;
