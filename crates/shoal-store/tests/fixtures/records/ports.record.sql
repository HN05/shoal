-- Rows as v0.21.0, the floor, wrote them: the reason in a column.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO ports(workspace_id,name,port,env_var,reason) VALUES ('work','api',4000,'API_PORT','Serve the API');
INSERT INTO ports(workspace_id,name,port,env_var,reason) VALUES ('work','web',4001,'WEB_PORT',NULL);
