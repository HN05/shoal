-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,2,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-2',NULL,3,NULL,NULL,NULL,0,'{"name":"space-2","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-3',NULL,4,NULL,NULL,NULL,0,'{"name":"space-3","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-4',NULL,5,NULL,NULL,NULL,0,'{"name":"space-4","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-5',NULL,6,NULL,NULL,NULL,0,'{"name":"space-5","created_at":0}',NULL);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('space-0','agent-0',0);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('space-1','agent-1',1);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('space-2','agent-2',0);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('space-3','agent-3',0);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('space-4','agent-4',0);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('space-5','agent-5',0);
INSERT INTO turn_retries(space_id,record) VALUES ('space-0','{"failure":"rate_limited","attempt":2,"due_at":1795721037,"resets_at":1795720977}');
INSERT INTO turn_retries(space_id,record) VALUES ('space-1','{"failure":"overloaded","attempt":1,"due_at":1795721037}');
INSERT INTO turn_retries(space_id,record) VALUES ('space-2','{"failure":"server_error","attempt":1,"due_at":1795721037}');
INSERT INTO turn_retries(space_id,record) VALUES ('space-3','{"failure":"other","attempt":1,"due_at":1795721037}');
COMMIT;
-- At agents migration 17, from which a retry names the key of the upstream
-- limit whose lift it waits for:
INSERT INTO turn_retries(space_id,record) VALUES ('space-4','{"failure":"rate_limited","attempt":1,"due_at":1795721037,"resets_at":1795720977,"limit":{"account":{"upstream":"https://gateway.example","account":"5e8b"},"model":"opus"}}');
INSERT INTO turn_retries(space_id,record) VALUES ('space-5','{"failure":"rate_limited","attempt":1,"due_at":1795721037,"limit":{"account":{"upstream":"https://gateway.example","account":"5e8b"}}}');
