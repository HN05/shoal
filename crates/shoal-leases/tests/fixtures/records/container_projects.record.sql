-- Rows as v0.21.0, the floor, wrote them: the Compose file, holder,
-- reason and error in columns, and no holder's ID for the user.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO container_projects(workspace_id,project,runtime,compose,state,acquirer,acquirer_id,reason,error)
    VALUES ('work','shoal-work','docker','compose.yaml','failed','user',NULL,'Run the API','port taken');
-- In another database:
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO container_projects(workspace_id,project,runtime,compose,state,acquirer,acquirer_id,reason,error)
    VALUES ('work','shoal-work','docker','compose.yaml','running','agent','work',NULL,NULL);
