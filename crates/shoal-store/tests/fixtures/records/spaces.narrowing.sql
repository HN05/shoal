-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-0',NULL,1,'{"merge":"gate","push":"propose"}',NULL,NULL,0,'{"name":"chat-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat-1',NULL,2,'{"control_any_space":"propose"}',NULL,NULL,0,'{"name":"chat-1","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat-1','00000000-0000-0000-0000-000000000000');
COMMIT;
