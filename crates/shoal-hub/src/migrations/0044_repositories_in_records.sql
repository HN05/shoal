-- The repositories machines register and the numbers the hub holds for
-- them move into the store's records, which the migration's Rust appended
-- before this drops their tables.
DROP TABLE hub_repositories;
DROP TABLE hub_repository_numbers;
