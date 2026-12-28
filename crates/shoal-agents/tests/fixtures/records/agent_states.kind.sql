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
-- At agents migration 36, from which an idle state keeps the wake that failed,
-- as a log entry the store appends: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','agent_states','space-2','space-2',0,X'83A873706163655F6964A773706163652D32A573696E6365CE6B08874DAB6661696C65645F77616B6581A56572726F72B47465726D696E616C20756E617661696C61626C65');
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','agent_states','space-3','space-3',0,X'83A873706163655F6964A773706163652D33A573696E6365CE6B08874DAB6661696C65645F77616B6582A56572726F72B47465726D696E616C20756E617661696C61626C65A4746F6C64C3');
