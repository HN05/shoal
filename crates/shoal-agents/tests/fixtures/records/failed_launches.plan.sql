-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-0',NULL,1,NULL,NULL,NULL,0,'{"name":"chat-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-1',NULL,2,NULL,NULL,NULL,0,'{"name":"chat-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-2',NULL,3,NULL,NULL,NULL,0,'{"name":"chat-2","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-3',NULL,4,NULL,NULL,NULL,0,'{"name":"chat-3","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-1','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-2','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-3','00000000-0000-0000-0000-000000000000');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-0','chat-0',NULL,'["bug"]','{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"}','{}',NULL,NULL,NULL,'{"name":"failed-0","agent":"claude","created_at":0,"issue_title":"Fix the login","error":"the agent did not start","failed_at":0}');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-1','chat-1',NULL,NULL,'{"launch":{"model":{"model":"sonnet"}}}','{}',NULL,NULL,NULL,'{"name":"failed-1","agent":"claude","created_at":1,"error":"the agent did not start","failed_at":1}');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-2','chat-2',NULL,NULL,'{"launch":{"model":{"effort":"low"}}}','{}',NULL,NULL,NULL,'{"name":"failed-2","agent":"claude","created_at":2,"error":"the agent did not start","failed_at":2}');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-3','chat-3',NULL,NULL,'{"launch":{}}','{}',NULL,NULL,NULL,'{"name":"failed-3","agent":"claude","created_at":3,"error":"the agent did not start","failed_at":3}');
COMMIT;
