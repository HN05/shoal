-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO executions(id,space_id,state) VALUES ('agent','space-0','running');
INSERT INTO agent_stops(execution_id,reason,resumes_when,turn)
    VALUES ('agent','memory is low','memory is free',3);
