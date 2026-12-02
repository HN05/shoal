-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO executions(id,space_id,state) VALUES ('agent','space-0','running');
INSERT INTO execution_subagents(execution_id,agent_id,started_at,starts,stops)
    VALUES ('agent','subagent-1',1795721037,2,1);
