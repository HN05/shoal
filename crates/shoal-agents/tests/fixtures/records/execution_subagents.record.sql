-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','00000000-0000-0000-0000-000000000000');
INSERT INTO executions(id,space_id,state,record) VALUES ('agent','space-0','running','{}');
INSERT INTO execution_subagents(execution_id,agent_id,record) VALUES ('agent','subagent-1','{"started_at":1795721037,"starts":2,"stops":1}');
COMMIT;
