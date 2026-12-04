-- A file's space no longer names its kind, so a removed space's files no
-- longer record whether it was a chat. The field edit drops the kind from
-- the journal's file events.
ALTER TABLE removed_space_files DROP COLUMN chat;
