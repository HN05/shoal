-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('app','/checkouts/app','app',0,'{"source":"https://forge.example/team/app","last_used":3,"workspaces_dir":"/root/app","shared_url":"https://forge.example/team/app"}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('tool','/checkouts/tool',NULL,1,'{"source":"/checkouts/tool","last_used":1,"workspaces_dir":"/root/tool","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('gone','/checkouts/gone',NULL,0,'{"source":"/checkouts/gone","last_used":0,"workspaces_dir":"/checkouts","shared_url":null}');
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'tool','move','moving',NULL,'{"source":"/checkouts/tool","destination":"/moved/tool","source_id":"1:2","destination_id":"1:3","states":{}}',1796480476);
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'gone','removal','removing_spaces',NULL,'{"workspace_paths":[]}',1796480476);
COMMIT;
