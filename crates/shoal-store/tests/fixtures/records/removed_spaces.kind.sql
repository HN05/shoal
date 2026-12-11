-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO removed_spaces(space_id,repository_id,chat,expires_at,record) VALUES ('work','repo',0,60,'{}');
INSERT INTO removed_spaces(space_id,repository_id,chat,expires_at,record) VALUES ('chat',NULL,1,60,'{}');
COMMIT;
