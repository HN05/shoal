-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (1,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/0',NULL,NULL,'{"space":"work","source":"message","name":"notes.md","bytes":12,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (2,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/1',NULL,NULL,'{"space":"work","source":"added","name":"notes.md","title":"Notes","bytes":12,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (3,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/2',NULL,NULL,'{"space":"work","source":"result","name":"notes.md","bytes":12,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (4,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/3',NULL,NULL,'{"space":"work","source":"alert","name":"notes.md","bytes":12,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (5,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/4',NULL,NULL,'{"space":"work","source":"thread","name":"notes.md","bytes":12,"created_at":1}');
INSERT INTO space_files(id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record) VALUES (6,'space','00000000-0000-0000-0000-000000000000',NULL,NULL,'/files/5',NULL,NULL,'{"space":"work","source":"handoff","name":"notes.md","bytes":12,"created_at":1}');
COMMIT;
