-- A removal record keeps what every space has, and its worktree's part
-- apart, so the record says itself whether the space had a worktree. The
-- preparation moves each record's fields there.
ALTER TABLE removed_spaces DROP COLUMN chat;
