-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record) VALUES ('work',1,'repo',100,'{"branch":"topic","cause":"manual","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","created_at":1,"files_omitted":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"before"}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record) VALUES ('work',2,'repo',101,'{"branch":null,"cause":"agent_stopped","commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","created_at":2,"files_omitted":false,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record) VALUES ('work',3,'repo',102,'{"branch":"topic","cause":"restore","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","created_at":3,"files_omitted":false,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record) VALUES ('work',4,'repo',103,'{"branch":"topic","cause":"removal","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","created_at":4,"files_omitted":false,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record) VALUES ('work',5,'repo',104,'{"branch":"copy","cause":"start","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","created_at":5,"files_omitted":false,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record) VALUES ('work',6,'repo',105,'{"branch":"copy","cause":"refresh","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","created_at":6,"files_omitted":false,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}');
COMMIT;
