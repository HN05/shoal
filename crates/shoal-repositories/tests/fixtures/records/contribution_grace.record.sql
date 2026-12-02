-- Rows as v0.21.0, the floor, wrote them: the end of the grace period in a
-- column.
INSERT INTO repositories(id,path,source,last_used,workspaces_dir)
    VALUES ('repo','/repo','https://forge.example/team/repo',1,'/root/repo');
INSERT INTO contribution_grace(repository_id,cleanup_at,claimed) VALUES ('repo',60,1);
