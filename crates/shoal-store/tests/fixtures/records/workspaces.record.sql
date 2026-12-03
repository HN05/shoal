-- Rows as v0.21.0, the floor, wrote them: the record's values in columns
-- of their own.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1),('work-1','workspace','repo','work-1',2),
        ('work-2','workspace','repo','work-2',3);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch)
    VALUES ('work-0','/work/0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0','topic-0');
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch,active_at,copied_from,
        copied_from_checkpoint,starting_checkpoint,starting_index,error,observed_branch,
        lifecycle_generation)
    VALUES ('work-1','/work/1','failed','cccccccccccccccccccccccccccccccccccccccc','/git/1','topic-1',
        5,'source',2,1,'cccccccccccccccccccccccccccccccccccccccc','setup failed','topic-1',3);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch,copied_from,starting_checkpoint,
        observed_branch)
    VALUES ('work-2','/work/2','ready','cccccccccccccccccccccccccccccccccccccccc','/git/2','topic-2',
        'source',3,'topic-2');
-- At core migration 420, which the record of a removal's directory follows
INSERT INTO spaces(id,repository_id,record,number)
    VALUES ('work-3','repo','{"name":"work-3"}',4);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch,record)
    VALUES ('work-3','/work/3','removing','cccccccccccccccccccccccccccccccccccccccc','/git/3','topic-3',
        '{"removal_directory":"1:2"}');
