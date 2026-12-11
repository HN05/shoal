-- A workspace's move to ready, its failed setup, its new branch and the
-- base its creation records journal their events from the writers that
-- make them, which read the workspace's record.
DROP TRIGGER workspace_ready;
DROP TRIGGER workspace_setup_failed;
DROP TRIGGER workspace_branch_renamed;
DROP TRIGGER workspace_base_recorded;
