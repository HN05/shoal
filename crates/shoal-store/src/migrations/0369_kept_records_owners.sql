-- The threads, changes and handoffs a removal record keeps, and the numbers
-- of threads, change through their owners' operations, which the spaces'
-- removal, restore, renumbering and forgetting call.
DROP TRIGGER thread_space_numbered;
DROP TRIGGER thread_space_restored;
DROP TRIGGER thread_space_removed;
DROP TRIGGER space_changes_space_removed;
DROP TRIGGER agent_handoff_space_removed;
DROP TRIGGER thread_removal_forgotten;
DROP TRIGGER space_changes_removal_forgotten;
DROP TRIGGER agent_handoff_removal_forgotten;
