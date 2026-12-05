-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-0','/work/0','topic-0','ready','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/0',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-1','/work/1','topic-1','failed','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/1',0,NULL,NULL,NULL,0,NULL,NULL,'{"active_at":5,"copy":{"from":"source","checkpoint":2,"starting_checkpoint":1,"index":"cccccccccccccccccccccccccccccccccccccccc"},"error":"setup failed","observed_branch":"topic-1","lifecycle_generation":3}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-2','/work/2','topic-2','ready','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/2',0,NULL,NULL,NULL,0,NULL,NULL,'{"copy":{"from":"source","starting_checkpoint":3},"observed_branch":"topic-2"}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-3','/work/3','topic-3','removing','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/3',0,NULL,NULL,NULL,0,NULL,NULL,'{"removal_directory":"1:2"}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-0','repo',1,NULL,NULL,NULL,0,'{"name":"work-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-1','repo',2,NULL,NULL,NULL,0,'{"name":"work-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-2','repo',3,NULL,NULL,NULL,0,'{"name":"work-2","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-3','repo',4,NULL,NULL,NULL,0,'{"name":"work-3"}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('work-1','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('work-2','00000000-0000-0000-0000-000000000000');
COMMIT;
