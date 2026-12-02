-- The kind of a pending worktree's source and the checkpoint it names move
-- back into the plan's record: no query reads them any more.
UPDATE workspaces
    SET pending_plan=json_patch(pending_plan, json_object('source',
        json_object('kind', pending_source, 'checkpoint', pending_checkpoint)))
    WHERE pending_plan IS NOT NULL;

ALTER TABLE workspaces DROP COLUMN pending_source;

ALTER TABLE workspaces DROP COLUMN pending_checkpoint;
