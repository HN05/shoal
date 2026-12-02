-- Rows as v0.21.0, the floor, wrote them: what was recorded in columns.
-- A row whose space is gone goes with core migration 371.
INSERT INTO spaces(id,kind,name) VALUES ('fix','chat','fix'),('plan','chat','plan');
INSERT INTO hub_package_states(space_id,sent,tried_at,unsent_since) VALUES ('fix','state-1',1700000000,1700000060);
INSERT INTO hub_package_states(space_id) VALUES ('plan');
