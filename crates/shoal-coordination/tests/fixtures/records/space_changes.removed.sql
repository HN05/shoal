-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','worker','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO space_changes(id,space_id,number,repository_id,author,kind,thread_id,start,end,latest_start,latest_end,state,removed,added,record) VALUES (1,'work',1,'repo','agent','text',NULL,NULL,NULL,NULL,NULL,'unchanged','["fn old() {}",""]','[]','{"space_name":"worker","made_at":1,"path":"src/lib.rs","before":0,"added":0,"removed":0,"latest_path":"src/lib.rs"}');
INSERT INTO space_changes(id,space_id,number,repository_id,author,kind,thread_id,start,end,latest_start,latest_end,state,removed,added,record) VALUES (2,'work',2,'repo','agent','text',NULL,NULL,NULL,NULL,NULL,'unchanged','[]','[]','{"space_name":"worker","made_at":1,"path":"src/lib.rs","before":0,"added":0,"removed":0,"latest_path":"src/lib.rs"}');
COMMIT;
