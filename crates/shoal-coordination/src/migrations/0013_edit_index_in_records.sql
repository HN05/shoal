-- The index of edit entries, the edits' state records and the posts'
-- pointers at edits move into the store's records, which the migration's
-- Rust appended before this drops their tables.
DROP TABLE thread_post_edits;
DROP TABLE edit_states;
DROP TABLE edit_entries;
