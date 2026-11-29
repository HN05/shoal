-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-0','/work/0','topic-0','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/0');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-0','{"setup":true,"post_setup":true}',NULL,0,'{"blocked_by":["api","#12"],"for":"blockers"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-1','workspace','repo','work-1',2);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-1','/work/1','topic-1','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/1');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-1','{"setup":true,"post_setup":true}',NULL,0,'{"for":"disk"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-2','workspace','repo','work-2',3);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-2','/work/2','topic-2','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/2');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-2','{"setup":true,"post_setup":true}',NULL,0,'{"for":"stopped"}');
