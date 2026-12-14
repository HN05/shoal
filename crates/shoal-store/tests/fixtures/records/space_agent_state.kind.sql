-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO executions(id,space_id,state,record) VALUES ('run-0','working','running','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-1','waiting','running','{}');
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('working','working','run-0');
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('waiting','waiting','run-1');
INSERT INTO space_agent_state(space_id,state) VALUES ('idle','idle');
INSERT INTO spaces(id,disposable,record) VALUES ('working',0,'{"name":"working","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('waiting',0,'{"name":"waiting","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('idle',0,'{"name":"idle","created_at":0}');
COMMIT;
