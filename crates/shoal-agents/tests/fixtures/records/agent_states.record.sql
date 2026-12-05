-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,2,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('space-0','idle',NULL);
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('space-1','working',NULL);
INSERT INTO agent_states(space_id,record) VALUES ('space-0','{"since":1795721037,"prompt_cache_expires_at":1795721337,"interrupted":true}');
INSERT INTO agent_states(space_id,record) VALUES ('space-1','{"since":1795721037}');
COMMIT;
