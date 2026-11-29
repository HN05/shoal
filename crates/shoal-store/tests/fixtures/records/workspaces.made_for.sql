-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,start_commit,made_for)
    VALUES ('work-0','/work/0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0','dddddddddddddddddddddddddddddddddddddddd','{"ref":"v1.0"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-1','workspace','repo','work-1',2);
INSERT INTO workspaces(id,path,state,base_commit,git_dir,start_commit,made_for)
    VALUES ('work-1','/work/1','ready','cccccccccccccccccccccccccccccccccccccccc','/git/1','dddddddddddddddddddddddddddddddddddddddd','{"pr":7}');
