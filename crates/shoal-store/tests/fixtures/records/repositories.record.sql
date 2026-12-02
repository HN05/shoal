-- Rows as v0.21.0, the floor, wrote them: the source, use, workspaces'
-- directory and shared URL in columns.
INSERT INTO repositories(id,path,source,last_used,workspaces_dir,shared_url)
    VALUES ('app','/root/app/checkout','https://forge.example/team/app',3,'/root/app','https://forge.example/team/app');
INSERT INTO repositories(id,path,source,last_used,workspaces_dir,shared_url)
    VALUES ('tool','/checkouts/tool','/checkouts/tool',1,'/root/tool',NULL);
