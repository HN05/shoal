-- A workspace's error, the branch its worktree was last seen on and how
-- often its lifecycle changed move into its record. No SQL reads inside a
-- record, so the lifecycle's writer counts its changes, the writer of the
-- observed branch journals a change of it, and the triggers that journal a
-- move to ready or a failed setup pass the record, whose error the
-- journal reads.
DROP TRIGGER workspace_lifecycle_changed;

DROP TRIGGER workspace_branch_changed;

DROP TRIGGER workspace_ready;

DROP TRIGGER workspace_setup_failed;

UPDATE workspaces SET record=json_patch(record, json_object(
    'error', error,
    'observed_branch', observed_branch,
    'lifecycle_generation', NULLIF(lifecycle_generation, 0)));

ALTER TABLE workspaces DROP COLUMN error;

ALTER TABLE workspaces DROP COLUMN observed_branch;

ALTER TABLE workspaces DROP COLUMN lifecycle_generation;

CREATE TRIGGER workspace_ready AFTER UPDATE OF state ON workspaces
WHEN NEW.state='ready' AND OLD.state IN ('preparing','failed','reconciling') BEGIN
    SELECT journal_append('ready', NEW.id, json_object('record', json(NEW.record)));
END;

CREATE TRIGGER workspace_setup_failed AFTER UPDATE OF state ON workspaces
WHEN NEW.state='failed' AND OLD.state='preparing' BEGIN
    SELECT journal_append('setup_failed', NEW.id, json_object('record', json(NEW.record)));
END;
