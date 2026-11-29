-- Rows as v0.21.0, the floor, wrote them:
-- postings in the shape they have now.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
COMMIT;
INSERT INTO reviews(workspace_id,target,opener,agent,model,state,created_at,posted)
    VALUES ('work','{"kind":"pr","url":"https://forge.example/team/repo/pulls/12","head":"topic","base":"main","post":true}','shoal','claude',NULL,'finished',0,'{"posted":"posted","url":"https://forge.example/team/repo/pulls/12#review-3"}');
INSERT INTO reviews(workspace_id,target,opener,agent,model,state,created_at,posted)
    VALUES ('work','{"kind":"pr","url":"https://forge.example/team/repo/pulls/12","head":"topic","base":"main","post":true}','shoal','claude',NULL,'finished',1,'{"posted":"failed","error":"the forge refused the review"}');
