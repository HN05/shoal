-- A removed space's name, the workspace a removed chat ran in and when a
-- removed workspace's checkpoint expires move back into the removal
-- record. Removal records and removed spaces' files grow with history,
-- and their expiry finds the ones to forget, which an index serves.
UPDATE removed_spaces SET record=json_set(record, '$.name', name);

UPDATE removed_spaces SET record=json_set(record, '$.chat.workspace.id', chat_workspace_id)
    WHERE chat_workspace_id IS NOT NULL;

UPDATE removed_spaces
    SET record=json_set(record, '$.checkpoint.expires_at', checkpoint_expires_at)
    WHERE checkpoint_expires_at IS NOT NULL;

ALTER TABLE removed_spaces DROP COLUMN name;

ALTER TABLE removed_spaces DROP COLUMN chat_workspace_id;

ALTER TABLE removed_spaces DROP COLUMN checkpoint_expires_at;

CREATE INDEX removed_spaces_expiry ON removed_spaces(expires_at);

CREATE INDEX removed_space_files_expiry ON removed_space_files(expires_at);
