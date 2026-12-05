-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-0','/work/0','topic-0','preparing','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/0',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-1','/work/1','topic-1','preparing','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/1',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work-2','/work/2','topic-2','preparing','cccccccccccccccccccccccccccccccccccccccc',NULL,'/git/2',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-0','repo',1,NULL,NULL,NULL,0,'{"name":"work-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-1','repo',2,NULL,NULL,NULL,0,'{"name":"work-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work-2','repo',3,NULL,NULL,NULL,0,'{"name":"work-2","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('work-1','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('work-2','00000000-0000-0000-0000-000000000000');
INSERT INTO waiting_preparations(workspace_id,steps,env,scope_space_id,for_agent,waits) VALUES ('work-0','{"setup":true,"post_setup":true}',NULL,NULL,0,'{"blocked_by":["api","#12"],"for":"blockers"}');
INSERT INTO waiting_preparations(workspace_id,steps,env,scope_space_id,for_agent,waits) VALUES ('work-1','{"setup":true,"post_setup":true}',NULL,NULL,0,'{"for":"disk"}');
INSERT INTO waiting_preparations(workspace_id,steps,env,scope_space_id,for_agent,waits) VALUES ('work-2','{"setup":true,"post_setup":true}',NULL,NULL,0,'{"for":"stopped"}');
COMMIT;
