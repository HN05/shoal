-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','work','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('other','/other','other','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('other','repo',2,NULL,NULL,NULL,0,'{"name":"other","created_at":0}',NULL);
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('demo','/demo','demo','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('demo','repo',3,NULL,NULL,NULL,0,'{"name":"demo","created_at":0}',NULL);
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('stopping','/stopping','stopping','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('stopping','repo',4,NULL,NULL,NULL,0,'{"name":"stopping","created_at":0}',NULL);
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('stopped','/stopped','stopped','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('stopped','repo',5,NULL,NULL,NULL,0,'{"name":"stopped","created_at":0}',NULL);
INSERT INTO container_projects(workspace_id,project,runtime,state,acquirer,for_agent,record) VALUES ('work','shoal-work','docker','failed','user',0,'{"compose":"compose.yaml","acquirer_id":"00000000-0000-0000-0000-000000000000","reason":"Run the API","error":"port taken"}');
INSERT INTO container_projects(workspace_id,project,runtime,state,acquirer,for_agent,record) VALUES ('other','shoal-other','podman','running','agent',1,'{"compose":"compose.yaml","acquirer_id":"other","reason":null,"error":null}');
INSERT INTO container_projects(workspace_id,project,runtime,state,acquirer,for_agent,record) VALUES ('demo','shoal-demo','docker','starting','demo',0,'{"compose":"compose.yaml","acquirer_id":"run","reason":null,"error":null}');
INSERT INTO container_projects(workspace_id,project,runtime,state,acquirer,for_agent,record) VALUES ('stopped','shoal-stopped','podman','stopped','user',0,'{"compose":"compose.yaml","acquirer_id":"00000000-0000-0000-0000-000000000000","reason":null,"error":null}');
COMMIT;
-- At leases migration 3, which lets a project be stopping:
BEGIN;
INSERT INTO container_projects(workspace_id,project,runtime,state,acquirer,for_agent,record) VALUES ('stopping','shoal-stopping','docker','stopping','user',0,'{"compose":"compose.yaml","acquirer_id":"00000000-0000-0000-0000-000000000000","reason":null,"error":null}');
COMMIT;
