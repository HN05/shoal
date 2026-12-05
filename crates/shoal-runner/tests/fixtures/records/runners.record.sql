-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo','repo',0,'{"source":"/repo","last_used":0,"workspaces_dir":null,"shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('other','/other','other',0,'{"source":"/other","last_used":0,"workspaces_dir":null,"shared_url":null}');
INSERT INTO runners(repository_id,record) VALUES ('repo','{"forge_repository":"https://forge.example/team/repo","runner":{"id":5,"uuid":"runner-uuid","token":"runner-token"}}');
INSERT INTO runners(repository_id,record) VALUES ('other','{"forge_repository":"https://github.example/team/repo","runner":null}');
COMMIT;
