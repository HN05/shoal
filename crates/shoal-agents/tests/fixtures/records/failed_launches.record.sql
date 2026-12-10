-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-0',NULL,1,NULL,NULL,NULL,0,'{"name":"chat-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-1',NULL,2,NULL,NULL,NULL,0,'{"name":"chat-1","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-1','00000000-0000-0000-0000-000000000000');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-0','chat-0',NULL,'[]','{"launch":{"issue":"https://forge.example/team/repo/issues/7"}}','{}',NULL,NULL,NULL,'{"name":"fix-login","agent":"claude","created_at":1795721037,"mode":"worker","issue_title":"Fix the login","scope":"coordinator","error":"its space left this machine, where shoal resume queues it again","failed_at":1795721040,"set_aside":"left"}');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-1','chat-1',NULL,NULL,'{"launch":{}}','{}',NULL,NULL,NULL,'{"name":"fix-login","agent":"claude","created_at":1795721037,"error":"setup failed","failed_at":1795721040}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-2',NULL,3,NULL,NULL,NULL,0,'{"name":"chat-2","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-2','00000000-0000-0000-0000-000000000000');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-2','chat-2',NULL,NULL,'{"launch":{}}','{}',NULL,NULL,NULL,'{"name":"fix-login","agent":"claude","created_at":1795721037,"error":"it waits for the resume of its restored space''s agents","set_aside":"restored","blockers":["https://forge.example/team/repo/pulls/4"],"failed_at":1795721040}');
COMMIT;
