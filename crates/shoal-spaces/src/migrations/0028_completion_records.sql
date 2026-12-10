-- The spaces' completions move into the spaces' records, which the
-- migration's Rust appended. Core keeps their table, unread, until the
-- floor passes this migration.
SELECT 1;
