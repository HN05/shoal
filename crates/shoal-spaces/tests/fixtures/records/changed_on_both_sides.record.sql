-- Rows as v0.21.0, the floor, wrote them: the check's values in columns
-- of their own beside the files it found.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch)
    VALUES ('work-0','/work/0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0','topic-0');
INSERT INTO changed_on_both_sides(workspace_id,target,target_commit,head,files)
    VALUES ('work-0','main','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb','["Cargo.lock","migrations/0042_users.sql"]');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-1','workspace','repo','work-1',2);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch)
    VALUES ('work-1','/work/1','ready','cccccccccccccccccccccccccccccccccccccccc','/git/1','topic-1');
INSERT INTO changed_on_both_sides(workspace_id,target,target_commit,head,files)
    VALUES ('work-1','main','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb','[]');
