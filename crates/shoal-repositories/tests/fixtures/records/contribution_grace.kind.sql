-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"https://forge.example/team/repo","last_used":1,"workspaces_dir":"/root/repo","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('other','/other',NULL,0,'{"source":"https://forge.example/team/other","last_used":2,"workspaces_dir":"/root/other","shared_url":null}');
INSERT INTO contribution_grace(repository_id,claimed,record) VALUES ('repo',1,'{"cleanup_at":60}');
INSERT INTO contribution_grace(repository_id,claimed,record) VALUES ('other',0,'{"cleanup_at":60}');
COMMIT;
