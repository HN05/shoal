-- Rows as core migration 401, which created the table, wrote them.
INSERT INTO spaces(id,name) VALUES ('work','work');
INSERT INTO executions(id,space_id,state) VALUES ('command','work','running'),('agent','work','running');
INSERT INTO execution_registrations(execution_id,record)
    VALUES ('command','{"scope_token":"token","agent_execution":"agent"}'),('agent','{}');
