-- Rows as core migration 364, which created the table, wrote them: the
-- record's values in columns of their own.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,repository_id,name,number)
    VALUES ('work-0','repo','work-0',1);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch)
    VALUES ('work-0','/work/0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0','topic-0');
INSERT INTO conflicts_between_spaces(workspace_id,other_id,head,other_head,branch,sensitive)
    VALUES ('work-0','other','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb','topic','digest');
