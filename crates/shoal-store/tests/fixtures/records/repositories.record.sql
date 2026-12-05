-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('app','/root/app/checkout',NULL,0,'{"source":"https://forge.example/team/app","last_used":3,"workspaces_dir":"/root/app","shared_url":"https://forge.example/team/app"}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('tool','/checkouts/tool',NULL,0,'{"source":"/checkouts/tool","last_used":1,"workspaces_dir":"/root/tool","shared_url":null}');
COMMIT;
