-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO executions(id,space_id,state,record) VALUES ('command','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('setup','work','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('restarted','work','running','{}');
INSERT INTO execution_registrations(execution_id,record) VALUES ('command','{"scope_token":"token","agent_execution":"agent"}');
INSERT INTO execution_registrations(execution_id,record) VALUES ('agent','{}');
INSERT INTO execution_registrations(execution_id,record) VALUES ('setup','{"scope_token":"token","stops_with_daemon":true}');
INSERT INTO execution_registrations(execution_id,record) VALUES ('restarted','{"scope_token":"token","restarted_from":["first","second"]}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('work',1,0,'{"name":"work","created_at":0}');
COMMIT;
