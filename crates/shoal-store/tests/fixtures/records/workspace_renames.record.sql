-- Rows as v0.21.0, the floor, wrote them: the record's value in a column
-- of its own.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch)
    VALUES ('work-0','/work/0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0','topic-0');
INSERT INTO workspace_renames(workspace_id,branch) VALUES ('work-0','fix-9');
