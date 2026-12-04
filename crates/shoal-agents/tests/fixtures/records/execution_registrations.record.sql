-- Rows as core migration 401, which created the table, wrote them.
INSERT INTO spaces(id,name) VALUES ('work','work');
INSERT INTO executions(id,space_id,state) VALUES ('command','work','running'),('agent','work','running');
INSERT INTO execution_registrations(execution_id,record)
    VALUES ('command','{"scope_token":"token","agent_execution":"agent"}'),('agent','{}');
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
