-- A space of either kind is disposable, so the flag moves from its
-- workspace's row to its own.
ALTER TABLE spaces ADD COLUMN disposable INTEGER NOT NULL DEFAULT 0
    CHECK(disposable IN (0,1));
UPDATE spaces SET disposable=1
    WHERE id IN (SELECT id FROM workspaces WHERE disposable=1);
ALTER TABLE workspaces DROP COLUMN disposable;
