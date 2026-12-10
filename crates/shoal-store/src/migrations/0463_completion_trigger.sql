-- The spaces' completions journal their withdrawal themselves since spaces
-- migration 28 moved them into records. The space_completion table stays,
-- unread, until the floor passes that migration.
DROP TRIGGER space_undone;
