-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (1,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/0','{"kind":"user"}',NULL,'{"space":"space","source":"thread","name":"f0","bytes":0,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (2,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/1','{"agent":"claude","execution":"run-1","kind":"agent","session":"s1"}',NULL,'{"space":"space","source":"thread","name":"f1","bytes":0,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (3,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/2','{"agent":"codex","execution":"run-2","kind":"agent"}',NULL,'{"space":"space","source":"thread","name":"f2","bytes":0,"created_at":1}');
COMMIT;
