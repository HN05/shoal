-- Rows as v0.21.0, the floor, wrote them:
-- models in the shape they have now.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
COMMIT;
INSERT INTO reviews(workspace_id,target,opener,agent,model,state,created_at,posted)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','{"model":"opus","effort":"high"}','finished',0,NULL);
INSERT INTO reviews(workspace_id,target,opener,agent,model,state,created_at,posted)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','{"model":"sonnet"}','finished',1,NULL);
INSERT INTO reviews(workspace_id,target,opener,agent,model,state,created_at,posted)
    VALUES ('work','{"kind":"workspace"}','shoal','claude','{"effort":"low"}','finished',2,NULL);
