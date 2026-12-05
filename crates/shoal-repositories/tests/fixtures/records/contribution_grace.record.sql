-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"https://forge.example/team/repo","last_used":1,"workspaces_dir":"/root/repo","shared_url":null}');
INSERT INTO contribution_grace(repository_id,claimed,record) VALUES ('repo',1,'{"cleanup_at":60}');
COMMIT;
