-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,record) VALUES ('waiting','{"name":"waiting","created_at":0}'), ('delivered','{"name":"delivered","created_at":0}');
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('waiting','run-0',0);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('delivered','run-1',1);
COMMIT;
