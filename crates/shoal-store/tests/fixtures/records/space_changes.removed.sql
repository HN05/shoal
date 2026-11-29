-- Rows as v0.21.0, the floor, wrote them:
-- lines in the shape they have now.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,path,removed,latest_path,state)
    VALUES ('work','worker',1,'repo','agent','text',1,'src/lib.rs','["fn old() {}",""]','src/lib.rs','unchanged');
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,path,removed,latest_path,state)
    VALUES ('work','worker',2,'repo','agent','text',1,'src/lib.rs','[]','src/lib.rs','unchanged');
