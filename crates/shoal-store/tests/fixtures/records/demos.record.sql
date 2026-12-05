-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','work','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-0','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-1','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-2','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-3','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-4','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-5','work','running','{}');
INSERT INTO demos(execution_id,workspace_id,name,record,has_run) VALUES ('run-0','work','demo-0','{"environment":{"SHOAL_SIM_UDID":"UDID-1"},"preset":"simulator"}',0);
INSERT INTO demos(execution_id,workspace_id,name,record,has_run) VALUES ('run-1','work','demo-1','{"preset":"web"}',0);
INSERT INTO demos(execution_id,workspace_id,name,record,has_run) VALUES ('run-2','work','demo-2','{"preset":"server"}',0);
INSERT INTO demos(execution_id,workspace_id,name,record,has_run) VALUES ('run-3','work','demo-3','{}',0);
INSERT INTO demos(execution_id,workspace_id,name,record,has_run) VALUES ('run-4','work','demo-4','{}',0);
INSERT INTO demos(execution_id,workspace_id,name,record,has_run) VALUES ('run-5','work','demo-5','{}',0);
COMMIT;
