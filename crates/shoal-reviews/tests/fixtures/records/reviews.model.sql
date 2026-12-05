-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','work','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (1,'work','{"kind":"workspace"}','shoal',NULL,'claude','{"model":"opus","effort":"high"}','finished',NULL,NULL,NULL,'{"created_at":0}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (2,'work','{"kind":"workspace"}','shoal',NULL,'claude','{"model":"sonnet"}','finished',NULL,NULL,NULL,'{"created_at":1}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (3,'work','{"kind":"workspace"}','shoal',NULL,'claude','{"effort":"low"}','finished',NULL,NULL,NULL,'{"created_at":2}');
COMMIT;
