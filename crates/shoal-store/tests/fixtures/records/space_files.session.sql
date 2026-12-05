-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (1,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/0','{"kind":"user"}','{"agent":"claude","file":"/sessions/s1.jsonl","integration":"claude","session":"s1","transcript":true}','{"space":"space","source":"handoff","name":"f0","bytes":0,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (2,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/1','{"kind":"user"}','{"agent":"codex","file":"/sessions/s2/agent.jsonl","integration":"codex","session":"s2"}','{"space":"space","source":"handoff","name":"f1","bytes":0,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (3,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/2','{"kind":"user"}','{"agent":"other","file":"/sessions/s3","integration":"none","session":"s3"}','{"space":"space","source":"handoff","name":"f2","bytes":0,"created_at":1}');
COMMIT;
