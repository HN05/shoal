-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','worker','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO space_changes(id,space_id,number,repository_id,author,kind,thread_id,start,end,latest_start,latest_end,state,removed,added,record) VALUES (1,'work',1,'repo','agent','text',NULL,5,6,7,8,'changed','[]','[]','{"space_name":"worker","made_at":1795721037,"path":"src/lib.rs","before":4,"added":2,"removed":1,"latest_path":"src/main.rs","turn":3,"execution":"6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f","commit":"4b825dc642cb6eb9a060e54bf8d69288fbee4904","blob":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","latest_blob":"5716ca5987cbf97d6bb54920bea6adde242d87e6"}');
INSERT INTO space_changes(id,space_id,number,repository_id,author,kind,thread_id,start,end,latest_start,latest_end,state,removed,added,record) VALUES (2,'work',2,'repo','others','binary',NULL,NULL,NULL,NULL,NULL,'unchanged','[]','[]','{"space_name":"worker","made_at":1795721037,"path":"logo.png","before":0,"added":0,"removed":0,"latest_path":"logo.png","size":2048}');
COMMIT;
