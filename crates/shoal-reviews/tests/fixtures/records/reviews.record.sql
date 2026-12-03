-- Rows as v0.21.0, the floor, wrote them: each value in a column of its
-- own.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
COMMIT;
INSERT INTO reviews(workspace_id,target,opener,agent,state,created_at)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','finished',1);
INSERT INTO reviews(workspace_id,target,opener,agent,reviewer,state,head,base,created_at,
        started_at,ended_at,summary,session)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','claude','finished','a1b2c3d',
        'f0e1d2c',1,2,3,'Two findings','session-1');
INSERT INTO reviews(workspace_id,target,opener,agent,state,created_at,ended_at,cancelled_by)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','cancelled',1,3,'work');
INSERT INTO reviews(workspace_id,target,opener,agent,state,created_at,waits_for_recovery)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','queued',1,1);
