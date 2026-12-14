-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent','space-0','running','{}');
INSERT INTO execution_subagents(execution_id,agent_id,record) VALUES ('agent','subagent-1','{"started_at":1795721037,"starts":2,"stops":1}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
COMMIT;
