-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO executions(id,space_id,state,record) VALUES ('command','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent','work','running','{}');
INSERT INTO execution_registrations(execution_id,record) VALUES ('command','{"scope_token":"token","agent_execution":"agent"}');
INSERT INTO execution_registrations(execution_id,record) VALUES ('agent','{}');
COMMIT;
-- At agents migration 12, from which a registration records that its
-- wrapper stops with the daemon:
INSERT INTO executions(id,space_id,state) VALUES ('setup','work','running');
INSERT INTO execution_registrations(execution_id,record)
    VALUES ('setup','{"scope_token":"token","stops_with_daemon":true}');
-- From which a restarted agent's registration records the executions it ran
-- as before:
INSERT INTO executions(id,space_id,state) VALUES ('restarted','work','running');
INSERT INTO execution_registrations(execution_id,record)
    VALUES ('restarted','{"scope_token":"token","restarted_from":["first","second"]}');
