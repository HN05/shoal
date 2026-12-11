-- The attached files and how long each removed space's files stay move into
-- the store's records, which the migration's Rust appended. Core keeps
-- their tables, unread, until the floor passes this migration. The files'
-- writers journal their additions and removals themselves.
DROP TRIGGER file_added;
DROP TRIGGER file_removed;
