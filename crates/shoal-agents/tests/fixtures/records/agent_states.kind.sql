-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_agent_state(space_id,state) VALUES ('space-0','idle');
INSERT INTO space_agent_state(space_id,state) VALUES ('space-1','working');
INSERT INTO agent_states(space_id,record) VALUES ('space-0','{"since":1795721037,"prompt_cache_expires_at":1795721337,"interrupted":true}');
INSERT INTO agent_states(space_id,record) VALUES ('space-1','{"since":1795721037}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-1',2,0,'{"name":"space-1","created_at":0}');
COMMIT;
