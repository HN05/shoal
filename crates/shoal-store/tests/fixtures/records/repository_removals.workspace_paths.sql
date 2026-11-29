-- Rows as v0.21.0, the floor, wrote them:
-- paths in the shape they have now.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo-0','/repo-0','/repo-0',1);
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo-1','/repo-1','/repo-1',1);
INSERT INTO repository_removals(repository_id,directory_id,workspace_paths)
    VALUES ('repo-0','1:2','["/work/fix","/work/docs"]');
INSERT INTO repository_removals(repository_id,directory_id,workspace_paths)
    VALUES ('repo-1','1:2','[]');
