-- A repository's removal forgets its triggers' runtime state through the
-- runner, which owns it.
DROP TRIGGER repository_triggers_removed;
