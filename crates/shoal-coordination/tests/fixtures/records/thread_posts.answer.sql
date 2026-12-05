-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','worker','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','space',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1}');
INSERT INTO thread_posts(id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,record) VALUES (1,1,'opener','space','work',0,0,NULL,NULL,'{"action":"pick","post":4,"values":{"database":"sqlite"}}','{"created_at":1,"text":"Which database?"}');
INSERT INTO thread_posts(id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,record) VALUES (2,1,'opener','space','work',0,0,NULL,NULL,'{"action":"choice-1"}','{"created_at":1,"text":"Which database?"}');
COMMIT;
