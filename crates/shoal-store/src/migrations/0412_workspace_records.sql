-- When a workspace was last active and what a copy started from move into
-- the workspace's record: no SQL constraint names them. A workspace
-- without either keeps an empty record.
ALTER TABLE workspaces ADD COLUMN record TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(record));

UPDATE workspaces SET record=json_patch('{}', json_object(
    'active_at', active_at,
    'copy', CASE WHEN starting_checkpoint IS NOT NULL THEN json_patch('{}', json_object(
        'from', copied_from, 'checkpoint', copied_from_checkpoint,
        'starting_checkpoint', starting_checkpoint, 'index', starting_index)) END));

ALTER TABLE workspaces DROP COLUMN active_at;

ALTER TABLE workspaces DROP COLUMN copied_from;

ALTER TABLE workspaces DROP COLUMN copied_from_checkpoint;

ALTER TABLE workspaces DROP COLUMN starting_checkpoint;

ALTER TABLE workspaces DROP COLUMN starting_index;
