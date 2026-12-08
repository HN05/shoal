-- Scope tokens and what recording edits diffs against and attributes by
-- move into the store's records, which the migration's Rust appended
-- before this drops their tables.
DROP TABLE space_scopes;
DROP TABLE space_change_numbers;
DROP TABLE space_change_bases;
DROP TABLE space_change_commands;
DROP TABLE space_edit_reports;
