-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','work','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO ports(workspace_id,name,port,env_var,record) VALUES ('work','web',4000,'SHOAL_PORT_WEB','{"reason":"Serve the API"}');
INSERT INTO ports(workspace_id,name,port,env_var,record) VALUES ('work','db',4001,'DB_PORT','{"reason":null}');
COMMIT;
