-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent-0','space-0','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent-1','space-0','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent-2','space-0','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent-3','space-0','running','{}');
INSERT INTO execution_unretried_turns(execution_id,record) VALUES ('agent-0','{"failure":"rate_limited"}');
INSERT INTO execution_unretried_turns(execution_id,record) VALUES ('agent-1','{"failure":"overloaded"}');
INSERT INTO execution_unretried_turns(execution_id,record) VALUES ('agent-2','{"failure":"server_error"}');
INSERT INTO execution_unretried_turns(execution_id,record) VALUES ('agent-3','{"failure":"other"}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
COMMIT;
