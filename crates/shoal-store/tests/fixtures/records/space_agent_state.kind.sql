-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,record) VALUES ('working','{"name":"working","created_at":0}'), ('waiting','{"name":"waiting","created_at":0}'), ('idle','{"name":"idle","created_at":0}');
INSERT INTO executions(id,space_id,state) VALUES ('run-0','working','running');
INSERT INTO executions(id,space_id,state) VALUES ('run-1','waiting','running');
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('working','working','run-0');
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('waiting','waiting','run-1');
INSERT INTO space_agent_state(space_id,state,execution_id) VALUES ('idle','idle',NULL);
COMMIT;
