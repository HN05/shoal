-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO space_change_bases(space_id,tree) VALUES ('work','4b825dc642cb6eb9a060e54bf8d69288fbee4904');
