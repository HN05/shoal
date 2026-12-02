-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO space_edit_reports(space_id,path,at) VALUES ('work','src/lib.rs',1795721037);
