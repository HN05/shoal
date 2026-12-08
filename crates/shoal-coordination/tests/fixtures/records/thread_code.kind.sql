-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','worker','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','space',NULL,'work',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Lexer","created_at":1795721037}');
INSERT INTO thread_posts(id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,record) VALUES (1,1,'opener','space','work',0,0,NULL,NULL,NULL,'{"created_at":1795721037,"text":"Here"}');
INSERT INTO thread_code(id,post_id,space_id,repository_id,start,end,latest_start,latest_end,state,record) VALUES (1,1,'work','repo',1,1,2,2,'changed','{"space_name":"worker","path":"src/lib.rs","latest_path":"src/lexer.rs","commit":"4b825dc642cb6eb9a060e54bf8d69288fbee4904","blob":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","snippet":"fn lex() {}","latest_blob":"5716ca5987cbf97d6bb54920bea6adde242d87e6"}');
INSERT INTO thread_code(id,post_id,space_id,repository_id,start,end,latest_start,latest_end,state,record) VALUES (2,1,'work','repo',NULL,NULL,NULL,NULL,'unchanged','{"space_name":"worker","path":"docs","latest_path":"docs"}');
INSERT INTO thread_code(id,post_id,space_id,repository_id,start,end,latest_start,latest_end,state,record) VALUES (3,1,'work','repo',NULL,NULL,NULL,NULL,'outdated','{"space_name":"worker","path":"gone.rs","latest_path":"gone.rs"}');
COMMIT;
