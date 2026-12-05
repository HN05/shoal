-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-0',NULL,1,NULL,NULL,NULL,0,'{"name":"chat-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-1',NULL,2,NULL,NULL,NULL,0,'{"name":"chat-1","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-1','00000000-0000-0000-0000-000000000000');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-0','chat-0',NULL,NULL,'{"launch":{}}','{}','{"merge":"gate","push":"propose"}',NULL,NULL,'{"name":"failed-0","agent":"claude","created_at":0,"error":"the agent did not start","failed_at":0}');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-1','chat-1',NULL,NULL,'{"launch":{}}','{}','{"control_any_space":"propose"}',NULL,NULL,'{"name":"failed-1","agent":"claude","created_at":0,"error":"the agent did not start","failed_at":0}');
COMMIT;
